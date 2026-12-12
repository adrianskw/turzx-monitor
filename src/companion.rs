//! Opt-in, read-only HTTPS feed for the phone. Requests use the widgets' cached state.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

use crate::widget::{Opts, Widget};
use crate::widgets::{
    agents::{AgentFeedState, Agents},
    ai_usage::AiUsage,
};

const DEFAULT_HOLD_SECS: u64 = 15 * 60;
const MAX_HOLD_SECS: u64 = 30 * 60;
const MAX_ACTIVE_WAITERS: usize = 8;
const WAITING_DEBOUNCE: Duration = Duration::from_secs(1);
const ROUTINE_DEBOUNCE: Duration = Duration::from_secs(6);

pub(crate) const fn shares(kind: &str) -> bool {
    matches!(kind.as_bytes(), b"ai_usage" | b"agents")
}

/// Reuse the display collectors where possible and fill in providers that the layout omits.
pub(crate) fn missing_widgets<'a>(
    widgets: impl Iterator<Item = &'a Arc<dyn Widget>>,
) -> Vec<Arc<dyn Widget>> {
    let mut providers = Vec::new();
    let mut has_agents = false;
    for widget in widgets {
        if let Some(usage) = widget.as_any().downcast_ref::<AiUsage>() {
            providers.extend(usage.providers());
        }
        has_agents |= widget.kind() == "agents";
    }
    let missing: Vec<_> = AiUsage::provider_names()
        .filter(|name| !providers.iter().any(|p| p.as_str() == *name))
        .map(|name| toml::Value::String(name.to_owned()))
        .collect();
    let mut extra: Vec<Arc<dyn Widget>> = Vec::new();
    if !missing.is_empty() {
        let mut opts = Opts::default();
        opts.0
            .insert("providers".into(), toml::Value::Array(missing));
        extra.push(Arc::new(
            AiUsage::new(opts).expect("default quota collector"),
        ));
    }
    if !has_agents {
        let mut opts = Opts::default();
        opts.0.insert("waiting".into(), toml::Value::Boolean(true));
        extra.push(Arc::new(
            Agents::new(opts).expect("default agent collector"),
        ));
    }
    extra
}

/// Binds the listener, retrying while the address is missing (e.g. a VPN such as Tailscale
/// that comes up after Turzx starts). Logs the first failure and the eventual success.
fn bind(addr: SocketAddr, shared: &Shared) -> Option<TcpListener> {
    const RETRY: Duration = Duration::from_secs(10);
    let mut waiting = false;
    loop {
        if !crate::app::RUNNING.load(Ordering::SeqCst) {
            return None;
        }
        {
            let g = shared.wait.lock().unwrap_or_else(|e| e.into_inner());
            if g.closed {
                return None;
            }
        }
        match TcpListener::bind(addr) {
            Ok(listener) => {
                crate::log::info(&format!("phone feed listening on {addr}"));
                return Some(listener);
            }
            Err(e) if !waiting => {
                crate::log::warning(&format!("phone bind {addr}: {e}; retrying every 10 s"));
                waiting = true;
            }
            Err(_) => {}
        }
        let g = shared.wait.lock().unwrap_or_else(|e| e.into_inner());
        if g.closed {
            return None;
        }
        let _ = shared.cv.wait_timeout(g, RETRY);
    }
}

pub(crate) fn config_path(preview: bool) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TURZX_PHONE_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".turzx-phone");
    (!preview && path.is_dir()).then_some(path)
}

#[derive(Clone, Default)]
struct Sources {
    usage: Vec<Arc<dyn Widget>>,
    agents: Option<Arc<dyn Widget>>,
}

struct WaitState {
    epoch: String,
    latest_rev: u64,
    released_rev: u64,
    away: bool,
    closed: bool,
    waiter_gen: u64,
    /// The newest wait from each client address. A client's new wait supersedes its own
    /// older one (left behind by a dropped connection), never another device's.
    latest_wait: HashMap<IpAddr, u64>,
    active_waiters: usize,
    last_state: AgentFeedState,
    pending_waiting_since: Option<Instant>,
    pending_routine_since: Option<Instant>,
}

impl WaitState {
    fn new(epoch: String) -> Self {
        Self {
            epoch,
            latest_rev: 0,
            released_rev: 0,
            away: false,
            closed: false,
            waiter_gen: 0,
            latest_wait: HashMap::new(),
            active_waiters: 0,
            last_state: AgentFeedState::default(),
            pending_waiting_since: None,
            pending_routine_since: None,
        }
    }

    /// A new wait from `peer`: it supersedes that client's older wait, if any.
    fn register_wait(&mut self, peer: IpAddr) -> u64 {
        self.waiter_gen = self.waiter_gen.wrapping_add(1);
        self.latest_wait.insert(peer, self.waiter_gen);
        self.waiter_gen
    }

    /// A wait ended; forget it unless the client has already sent a newer one.
    fn finish_wait(&mut self, peer: IpAddr, my_gen: u64) {
        if self.latest_wait.get(&peer) == Some(&my_gen) {
            self.latest_wait.remove(&peer);
        }
    }

    fn has_pending(&self) -> bool {
        self.pending_waiting_since.is_some() || self.pending_routine_since.is_some()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AgentUpdate {
    WaitingBump { rev: u64, away: bool },
    RoutineBump { rev: u64 },
    RoutineHeld { rev: u64 },
}

fn evaluate_agents(
    state: &mut WaitState,
    current: AgentFeedState,
    now: Instant,
) -> Option<AgentUpdate> {
    if current.waiting != state.last_state.waiting {
        state.pending_routine_since = None;
        let since = *state.pending_waiting_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= WAITING_DEBOUNCE {
            state.pending_waiting_since = None;
            state.last_state = current;
            state.latest_rev += 1;
            state.released_rev = state.latest_rev;
            return Some(AgentUpdate::WaitingBump {
                rev: state.latest_rev,
                away: state.away,
            });
        }
        return None;
    }
    state.pending_waiting_since = None;

    if current.states != state.last_state.states || current.bridges != state.last_state.bridges {
        let since = *state.pending_routine_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= ROUTINE_DEBOUNCE {
            state.pending_routine_since = None;
            state.last_state = current;
            state.latest_rev += 1;
            if state.away {
                state.released_rev = state.latest_rev;
                return Some(AgentUpdate::RoutineBump {
                    rev: state.latest_rev,
                });
            }
            return Some(AgentUpdate::RoutineHeld {
                rev: state.latest_rev,
            });
        }
        return None;
    }
    state.pending_routine_since = None;
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitDecision {
    Shutdown,
    Superseded,
    Send(&'static str),
    Wait(Duration),
}

fn wait_decision(
    state: &WaitState,
    peer: IpAddr,
    my_gen: u64,
    client_epoch: Option<&str>,
    client_rev: Option<u64>,
    deadline: Instant,
    now: Instant,
) -> WaitDecision {
    if state.closed {
        return WaitDecision::Shutdown;
    }
    if state.latest_wait.get(&peer) != Some(&my_gen) {
        return WaitDecision::Superseded;
    }
    if client_epoch != Some(state.epoch.as_str()) {
        return WaitDecision::Send("epoch");
    }
    if client_rev.is_none_or(|r| r > state.latest_rev) {
        return WaitDecision::Send("cursor");
    }
    if client_rev.is_some_and(|r| state.released_rev > r) {
        return WaitDecision::Send("rev");
    }
    if now >= deadline {
        return WaitDecision::Send("timeout");
    }
    WaitDecision::Wait(deadline.saturating_duration_since(now))
}

fn make_epoch() -> String {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos()) as u64;
    let mut x = nanos ^ ((std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    format!("{x:016x}")
}

struct Shared {
    sources: Mutex<Sources>,
    wait: Mutex<WaitState>,
    cv: Condvar,
    pending_debounce: AtomicBool,
    sample: Mutex<u64>,
}

impl Shared {
    fn new(epoch: String) -> Self {
        Self {
            sources: Mutex::new(Sources::default()),
            wait: Mutex::new(WaitState::new(epoch)),
            cv: Condvar::new(),
            pending_debounce: AtomicBool::new(false),
            sample: Mutex::new(0),
        }
    }

    // Stamp snapshots in capture order. An agent revision alone cannot order two quota
    // readings with the same agents, and network completion order can differ.
    fn capture(&self) -> (Value, String, u64) {
        let mut sample = self.sample.lock().unwrap_or_else(|e| e.into_inner());
        *sample += 1;
        let (epoch, rev) = {
            let state = self.wait.lock().unwrap_or_else(|e| e.into_inner());
            (state.epoch.clone(), state.latest_rev)
        };
        let mut value = snapshot(&self.sources, &epoch, rev);
        value["sample"] = json!(*sample);
        (value, epoch, rev)
    }

    fn set_away(&self, away: bool) {
        let released = {
            let mut g = self.wait.lock().unwrap_or_else(|e| e.into_inner());
            g.away = away;
            if away && g.released_rev < g.latest_rev {
                g.released_rev = g.latest_rev;
                self.cv.notify_all();
                Some((g.epoch.clone(), g.released_rev))
            } else {
                None
            }
        };
        if let Some((epoch, rev)) = released {
            record_event(&format!("release\tepoch={epoch}\trev={rev}\treason=away"));
        }
    }

    fn observe_agents(&self) {
        let agents = {
            let sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
            sources.agents.clone()
        };
        let Some(agents) = agents.as_ref().and_then(|w| w.as_any().downcast_ref::<Agents>()) else {
            return;
        };
        let current = agents.phone_state();
        let (update, pending, epoch) = {
            let mut g = self.wait.lock().unwrap_or_else(|e| e.into_inner());
            let update = evaluate_agents(&mut g, current, Instant::now());
            if matches!(
                update,
                Some(AgentUpdate::WaitingBump { .. } | AgentUpdate::RoutineBump { .. })
            ) {
                self.cv.notify_all();
            }
            let epoch = update.as_ref().map(|_| g.epoch.clone());
            (update, g.has_pending(), epoch)
        };
        self.pending_debounce.store(pending, Ordering::Relaxed);
        let Some(epoch) = epoch else { return };
        match update {
            Some(AgentUpdate::WaitingBump { rev, away }) => {
                record_event(&format!("bump\tepoch={epoch}\trev={rev}\tkind=waiting\taway={away}"));
            }
            Some(AgentUpdate::RoutineBump { rev }) => {
                record_event(&format!("bump\tepoch={epoch}\trev={rev}\tkind=routine\taway=true"));
            }
            Some(AgentUpdate::RoutineHeld { rev }) => {
                record_event(&format!("hold\tepoch={epoch}\trev={rev}\tkind=routine\taway=false"));
            }
            None => {}
        }
    }

    fn shutdown(&self) {
        let mut g = self.wait.lock().unwrap_or_else(|e| e.into_inner());
        g.closed = true;
        self.cv.notify_all();
    }
}

pub(crate) struct Companion(Arc<Shared>);

impl Companion {
    pub(crate) fn start(dir: &Path) -> Result<Self, String> {
        let file = |name| fs::read(dir.join(name)).map_err(|e| format!("phone {name}: {e}"));
        let addr = String::from_utf8(file("listen")?)
            .ok()
            .and_then(|addr| addr.trim().parse::<SocketAddr>().ok())
            .filter(|addr| !addr.ip().is_unspecified() && addr.port() != 0)
            .ok_or("phone listener needs a specific IP address and port")?;
        let mut authorization = file("token")?;
        authorization.truncate(authorization.trim_ascii_end().len());
        if authorization.len() != 64 || !authorization.iter().all(u8::is_ascii_hexdigit) {
            return Err("phone pairing token is invalid".into());
        }
        let authorization = [b"Bearer ", authorization.as_slice()].concat();
        let cert = CertificateDer::from(file("certificate.der")?);
        let key = PrivatePkcs8KeyDer::from(file("private.der")?);
        let tls =
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_no_client_auth()
                .with_single_cert(vec![cert], key.into())
                .map_err(|e| format!("phone TLS: {e}"))?;
        let shared = Arc::new(Shared::new(make_epoch()));
        let accept_shared = shared.clone();
        let config = Arc::new(tls);
        std::thread::Builder::new()
            .name("turzx-phone".into())
            .spawn(move || {
                let Some(listener) = bind(addr, &accept_shared) else {
                    return;
                };
                for socket in listener.incoming() {
                    match socket {
                        Ok(socket) => {
                            let _ = handle(socket, config.clone(), &accept_shared, &authorization);
                        }
                        // A failed accept (aborted connection, out of descriptors) is transient:
                        // log it and keep serving instead of ending the phone feed for good.
                        Err(e) => {
                            crate::log::warning(&format!("phone accept: {e}"));
                            std::thread::sleep(Duration::from_millis(200));
                        }
                    }
                }
            })
            .map_err(|e| format!("phone listener: {e}"))?;
        Ok(Self(shared))
    }

    pub(crate) fn set_widgets<'a>(&self, widgets: impl Iterator<Item = &'a Arc<dyn Widget>>) {
        let mut sources = Sources::default();
        for widget in widgets {
            match widget.kind() {
                "ai_usage" => sources.usage.push(widget.clone()),
                "agents" if sources.agents.is_none() => sources.agents = Some(widget.clone()),
                _ => {}
            }
        }
        *self.0.sources.lock().unwrap_or_else(|e| e.into_inner()) = sources;
    }

    pub(crate) fn set_away(&self, away: bool) {
        self.0.set_away(away);
    }

    pub(crate) fn observe_agents(&self) {
        self.0.observe_agents();
    }

    pub(crate) fn tick(&self) {
        if self.0.pending_debounce.load(Ordering::Relaxed) {
            self.0.observe_agents();
        }
    }

    pub(crate) fn shutdown(&self) {
        self.0.shutdown();
    }
}

impl Drop for Companion {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

fn snapshot(sources: &Mutex<Sources>, epoch: &str, rev: u64) -> Value {
    let sources = sources.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut usage: Vec<Value> = Vec::new();
    for collector in sources
        .usage
        .iter()
        .filter_map(|w| w.as_any().downcast_ref::<AiUsage>())
    {
        for row in collector.phone_usage() {
            if let Some(current) = usage
                .iter_mut()
                .find(|existing| existing["id"] == row["id"])
            {
                if row["observed_at"].as_f64().unwrap_or_default()
                    > current["observed_at"].as_f64().unwrap_or_default()
                {
                    *current = row;
                }
            } else {
                usage.push(row);
            }
        }
    }
    let agents = sources
        .agents
        .as_ref()
        .and_then(|w| w.as_any().downcast_ref::<Agents>());
    json!({
        "version": 1,
        "epoch": epoch,
        "rev": rev,
        "usage": usage,
        "agents": agents.map(Agents::phone_agents),
    })
}

/// Where the event log lives. None under test: the tests run real requests, which would
/// otherwise land in the user's own log beside the live service's.
fn event_log_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|dir| dir.join("turzx"))
}

/// The phone feed's half of the event log the phone and watch apps keep (see android/README.md):
/// one tab-separated line per request in `$XDG_STATE_HOME/turzx/events.log` (wall-clock ms,
/// component, event, fields), rotated to `events.1.log` at 1 MB (about two weeks). Diagnostics only: errors are
/// ignored, and no token or body is written.
fn record_event(event: &str) {
    const MAX_BYTES: u64 = 1024 * 1024;
    static LOG_LOCK: Mutex<()> = Mutex::new(());
    let Some(dir) = event_log_dir() else {
        return;
    };
    let path = dir.join("events.log");
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(&path, dir.join("events.1.log"));
    }
    let _ = fs::create_dir_all(&dir);
    let millis = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(format!("{millis}\tdesktop\t{event}\n").as_bytes());
    }
}

fn enable_tcp_keepalive(socket: &TcpStream) {
    let fd = socket.as_raw_fd();
    let on: libc::c_int = 1;
    let idle: libc::c_int = 120;
    let interval: libc::c_int = 30;
    let count: libc::c_int = 3;
    unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_KEEPALIVE,
            (&on as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
        libc::setsockopt(
            fd,
            libc::IPPROTO_TCP,
            libc::TCP_KEEPIDLE,
            (&idle as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
        libc::setsockopt(
            fd,
            libc::IPPROTO_TCP,
            libc::TCP_KEEPINTVL,
            (&interval as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
        libc::setsockopt(
            fd,
            libc::IPPROTO_TCP,
            libc::TCP_KEEPCNT,
            (&count as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
}

struct WaitQuery {
    epoch: Option<String>,
    rev: Option<u64>,
    hold_secs: u64,
}

fn parse_wait_query(query: Option<&str>) -> WaitQuery {
    let mut parsed = WaitQuery {
        epoch: None,
        rev: None,
        hold_secs: DEFAULT_HOLD_SECS,
    };
    let Some(query) = query else {
        return parsed;
    };
    for pair in query.split('&') {
        let Some((key, val)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "epoch" if !val.is_empty() && val.len() <= 64 => {
                parsed.epoch = Some(val.to_string());
            }
            "rev" => {
                if let Ok(rev) = val.parse::<u64>() {
                    parsed.rev = Some(rev);
                }
            }
            "hold" => {
                if let Ok(hold) = val.parse::<u64>() {
                    parsed.hold_secs = hold.clamp(1, MAX_HOLD_SECS);
                }
            }
            _ => {}
        }
    }
    parsed
}

fn write_json_response(
    stream: &mut StreamOwned<ServerConnection, TcpStream>,
    status: &str,
    body: &str,
) -> io::Result<()> {
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}"
    )?;
    stream.conn.send_close_notify();
    stream.flush()
}

fn write_no_content(stream: &mut StreamOwned<ServerConnection, TcpStream>) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    )?;
    stream.conn.send_close_notify();
    stream.flush()
}

/// Reads request bytes, giving up at `deadline`. rustls' blocking `Stream::read` keeps reading
/// until the handshake or a whole record is in, and each socket read gets the full timeout, so a
/// client sending a byte every few seconds held the one accept thread, and with it every other
/// phone request, for as long as it kept going. This checks the deadline before each socket read.
fn read_before(
    stream: &mut StreamOwned<ServerConnection, TcpStream>,
    buf: &mut [u8],
    deadline: Instant,
) -> io::Result<usize> {
    let StreamOwned { conn, sock } = stream;
    loop {
        if conn.wants_write() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            sock.set_write_timeout(Some(remaining))?;
            while conn.wants_write() {
                conn.write_tls(sock)?;
            }
        }
        match conn.reader().read(buf) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            done => return done,
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        sock.set_read_timeout(Some(remaining))?;
        if conn.read_tls(sock)? == 0 {
            return Ok(0);
        }
        if let Err(e) = conn.process_new_packets() {
            let _ = conn.write_tls(sock); // the alert, best effort
            return Err(io::Error::other(e));
        }
    }
}

enum Route {
    Error(&'static str),
    Snapshot,
    Wait(WaitQuery),
}

struct WaiterGuard<'a>(&'a Shared);

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.0.wait.lock().unwrap_or_else(|e| e.into_inner());
        g.active_waiters = g.active_waiters.saturating_sub(1);
    }
}

fn handle(
    socket: TcpStream,
    config: Arc<ServerConfig>,
    shared: &Arc<Shared>,
    authorization: &[u8],
) -> io::Result<()> {
    let started = Instant::now();
    let timeout = Duration::from_secs(3);
    let peer = socket
        .peer_addr()
        .map_or(IpAddr::from([0, 0, 0, 0]), |a| a.ip());
    socket.set_write_timeout(Some(timeout))?;
    let conn = ServerConnection::new(config).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(conn, socket);
    let deadline = Instant::now() + timeout;
    let mut buffer = [0; 4096];
    let mut filled = 0;
    let route = loop {
        if filled == buffer.len() {
            return Ok(());
        }
        let count = read_before(&mut stream, &mut buffer[filled..], deadline)?;
        if count == 0 {
            return Ok(());
        }
        filled += count;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&buffer[..filled]) {
            Ok(httparse::Status::Partial) => continue,
            Err(_) => break Route::Error("400 Bad Request"),
            Ok(httparse::Status::Complete(_)) => {
                if !request.headers.iter().any(|header| {
                    header.name.eq_ignore_ascii_case("Authorization")
                        && bool::from(header.value.ct_eq(authorization))
                }) {
                    break Route::Error("401 Unauthorized");
                }
                if request.method != Some("GET") {
                    break Route::Error("404 Not Found");
                }
                let raw_path = request.path.unwrap_or("");
                let (path, query) = match raw_path.split_once('?') {
                    Some((p, q)) => (p, Some(q)),
                    None => (raw_path, None),
                };
                match path {
                    "/v1/snapshot" => break Route::Snapshot,
                    "/v1/wait" => break Route::Wait(parse_wait_query(query)),
                    _ => break Route::Error("404 Not Found"),
                }
            }
        }
    };
    stream.sock.set_write_timeout(Some(timeout))?;

    match route {
        Route::Error(status) => {
            let sent = write_json_response(&mut stream, status, "{}");
            record_event(&format!(
                "serve\tstatus={}\tbytes=2\tms={}\twaiting=-1\tok={}",
                &status[..3],
                started.elapsed().as_millis(),
                sent.is_ok()
            ));
            sent
        }
        Route::Snapshot => {
            let (value, epoch, rev) = shared.capture();
            let waiting = value["agents"]["possibly_waiting"].as_i64().unwrap_or(-1);
            let body = value.to_string();
            let length = body.len();
            let sent = write_json_response(&mut stream, "200 OK", &body);
            record_event(&format!(
                "serve\tstatus=200\tbytes={length}\tms={}\tepoch={epoch}\trev={rev}\twaiting={waiting}\tok={}",
                started.elapsed().as_millis(),
                sent.is_ok()
            ));
            sent
        }
        Route::Wait(query) => {
            let (my_gen, busy) = {
                let mut g = shared.wait.lock().unwrap_or_else(|e| e.into_inner());
                if g.closed {
                    return Ok(());
                }
                if g.active_waiters >= MAX_ACTIVE_WAITERS {
                    (0, true)
                } else {
                    g.active_waiters += 1;
                    (0, false)
                }
            };
            let _ = my_gen;
            if busy {
                let sent = write_json_response(&mut stream, "503 Service Unavailable", "{}");
                record_event(&format!(
                    "wait\tstatus=503\theld_ms={}\treleased_by=busy\tok={}",
                    started.elapsed().as_millis(),
                    sent.is_ok()
                ));
                return sent;
            }
            enable_tcp_keepalive(&stream.sock);
            let waiter_shared = shared.clone();
            let (tx_gen, rx_gen) = std::sync::mpsc::sync_channel::<u64>(1);
            match std::thread::Builder::new()
                .name("turzx-wait".into())
                .spawn(move || {
                    let _guard = WaiterGuard(&waiter_shared);
                    let Ok(my_gen) = rx_gen.recv() else {
                        return;
                    };
                    serve_wait(stream, &waiter_shared, peer, my_gen, query, started);
                }) {
                Ok(_) => {
                    let my_gen = {
                        let mut g = shared.wait.lock().unwrap_or_else(|e| e.into_inner());
                        let gen_id = g.register_wait(peer);
                        shared.cv.notify_all();
                        gen_id
                    };
                    let _ = tx_gen.send(my_gen);
                }
                Err(_) => {
                    WaiterGuard(shared);
                }
            }
            Ok(())
        }
    }
}

fn serve_wait(
    mut stream: StreamOwned<ServerConnection, TcpStream>,
    shared: &Shared,
    peer: IpAddr,
    my_gen: u64,
    query: WaitQuery,
    started: Instant,
) {
    let deadline = started + Duration::from_secs(query.hold_secs);
    let outcome = {
        let mut g = shared.wait.lock().unwrap_or_else(|e| e.into_inner());
        let outcome = loop {
            match wait_decision(
                &g,
                peer,
                my_gen,
                query.epoch.as_deref(),
                query.rev,
                deadline,
                Instant::now(),
            ) {
                WaitDecision::Shutdown => break Err("shutdown"),
                WaitDecision::Superseded => break Err("superseded"),
                WaitDecision::Send(reason) => break Ok(reason),
                WaitDecision::Wait(delay) => {
                    let (guard, _) = shared
                        .cv
                        .wait_timeout(g, delay)
                        .unwrap_or_else(|e| e.into_inner());
                    g = guard;
                }
            }
        };
        g.finish_wait(peer, my_gen);
        outcome
    };

    let _ = stream.sock.set_write_timeout(Some(Duration::from_secs(3)));
    match outcome {
        Err("shutdown") => {
            record_event(&format!(
                "wait\tstatus=0\theld_ms={}\treleased_by=shutdown\tok=false",
                started.elapsed().as_millis()
            ));
        }
        Err(reason) => {
            let sent = write_no_content(&mut stream);
            record_event(&format!(
                "wait\tstatus=204\theld_ms={}\treleased_by={reason}\tok={}",
                started.elapsed().as_millis(),
                sent.is_ok()
            ));
        }
        Ok(released_by) => {
            let (value, epoch, rev) = shared.capture();
            let waiting = value["agents"]["possibly_waiting"].as_i64().unwrap_or(-1);
            let body = value.to_string();
            let length = body.len();
            let sent = write_json_response(&mut stream, "200 OK", &body);
            record_event(&format!(
                "wait\tstatus=200\tbytes={length}\theld_ms={}\treleased_by={released_by}\tepoch={epoch}\trev={rev}\twaiting={waiting}\tok={}",
                started.elapsed().as_millis(),
                sent.is_ok()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dribbling_client_gives_up_at_the_deadline() {
        // No certificate is needed: the handshake never gets that far.
        #[derive(Debug)]
        struct NoCert;
        impl rustls::server::ResolvesServerCert for NoCert {
            fn resolve(
                &self,
                _: rustls::server::ClientHello<'_>,
            ) -> Option<Arc<rustls::sign::CertifiedKey>> {
                None
            }
        }
        let config = Arc::new(
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_cert_resolver(Arc::new(NoCert)),
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(addr).unwrap();
            // A handshake record header announcing 512 bytes, then a byte every 50 ms.
            let _ = socket.write_all(&[0x16, 0x03, 0x01, 0x02, 0x00]);
            for _ in 0..40 {
                if socket.write_all(&[0]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let (socket, _) = listener.accept().unwrap();
        let mut stream = StreamOwned::new(ServerConnection::new(config).unwrap(), socket);
        let started = Instant::now();
        let read = read_before(&mut stream, &mut [0; 64], started + Duration::from_millis(300));
        let held = started.elapsed();
        drop(stream);
        client.join().unwrap();
        assert!(read.is_err());
        assert!(held < Duration::from_millis(600), "held {held:?}");
    }

    #[test]
    fn snapshots_are_ordered_even_without_an_agent_revision() {
        let shared = Shared::new("test-epoch".into());
        let (first, _, first_rev) = shared.capture();
        let (second, _, second_rev) = shared.capture();
        assert_eq!(first_rev, second_rev);
        assert_eq!(first["sample"], 1);
        assert_eq!(second["sample"], 2);
    }

    #[test]
    fn every_layout_exports_all_providers_once() {
        for layout in ["compact5", "default", "dense-vertical"] {
            let path = crate::app::layout_path(layout, None);
            let cfg = crate::app::load_config(&path, true).unwrap();
            let visible: Vec<_> = cfg.slots.into_iter().map(|slot| slot.widget).collect();
            let hidden = missing_widgets(visible.iter());
            let companion = Companion(Arc::new(Shared::new("test-epoch".into())));
            companion.set_widgets(visible.iter().chain(&hidden));
            let reading = snapshot(&companion.0.sources, "test-epoch", 7);
            let mut ids: Vec<_> = reading["usage"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["id"].as_str().unwrap())
                .collect();
            ids.sort_unstable();
            assert_eq!(ids, ["agy", "claude", "codex"], "{layout}");
            assert_eq!(reading["epoch"], "test-epoch");
            assert_eq!(reading["rev"], 7);
            assert!(reading["agents"].is_object(), "{layout}");
        }
    }

    #[test]
    fn phone_feed_detects_waiting_without_layout_waiting_option() {
        let opts = Opts::default();
        assert!(!opts.truthy("waiting", false));
        let agents = Agents::new(opts).unwrap();
        agents.sample();
        let state = agents.phone_state();
        assert_eq!(state.waiting.len(), 1);
        let payload = agents.phone_agents();
        assert_eq!(payload["possibly_waiting"], 1);
    }

    #[test]
    fn waiting_bypasses_desk_gate_and_swapped_waiters_bump_rev() {
        let mut st = WaitState::new("e1".into());
        let t0 = Instant::now();
        let a = PathBuf::from("/tmp/a.jsonl");
        let b = PathBuf::from("/tmp/b.jsonl");

        // Waiting session enters while at desk (away=false) with 1s debounce.
        let s1 = AgentFeedState {
            waiting: vec![a.clone()],
            states: vec![(a.clone(), "possibly_waiting")],
            ..Default::default()
        };
        assert_eq!(evaluate_agents(&mut st, s1.clone(), t0), None);
        assert_eq!(
            evaluate_agents(&mut st, s1, t0 + WAITING_DEBOUNCE),
            Some(AgentUpdate::WaitingBump {
                rev: 1,
                away: false
            })
        );
        assert_eq!(st.released_rev, 1);

        // Replacing waiting session A with B keeps count=1 but still bumps.
        let s2 = AgentFeedState {
            waiting: vec![b.clone()],
            states: vec![
                (a.clone(), "working"),
                (b.clone(), "possibly_waiting"),
            ],
            ..Default::default()
        };
        let t1 = t0 + Duration::from_secs(5);
        assert_eq!(evaluate_agents(&mut st, s2.clone(), t1), None);
        assert_eq!(
            evaluate_agents(&mut st, s2, t1 + WAITING_DEBOUNCE),
            Some(AgentUpdate::WaitingBump {
                rev: 2,
                away: false
            })
        );
        assert_eq!(st.released_rev, 2);
    }

    #[test]
    fn routine_churn_holds_at_desk_and_releases_when_away() {
        let shared = Shared::new("e1".into());
        let t0 = Instant::now();
        let a = PathBuf::from("/tmp/a.jsonl");

        let s1 = AgentFeedState {
            waiting: vec![],
            states: vec![(a.clone(), "working")],
            ..Default::default()
        };
        {
            let mut g = shared.wait.lock().unwrap();
            assert_eq!(evaluate_agents(&mut g, s1.clone(), t0), None);
            assert_eq!(
                evaluate_agents(&mut g, s1, t0 + ROUTINE_DEBOUNCE),
                Some(AgentUpdate::RoutineHeld { rev: 1 })
            );
            assert_eq!(g.latest_rev, 1);
            assert_eq!(g.released_rev, 0);
        }

        // Stepping away releases the held routine revision.
        shared.set_away(true);
        let g = shared.wait.lock().unwrap();
        assert_eq!(g.released_rev, 1);
    }

    #[test]
    fn wait_decision_releases_for_cursor_changes_timeout_or_shutdown() {
        let mut st = WaitState::new("new-epoch".into());
        st.latest_rev = 0;
        st.released_rev = 0;
        let phone = IpAddr::from([100, 64, 0, 2]);
        assert_eq!(st.register_wait(phone), 1);
        let now = Instant::now();
        let deadline = now + Duration::from_secs(900);

        // Client holding rev=90 from old epoch must wake immediately after desktop restart.
        assert_eq!(
            wait_decision(&st, phone, 1, Some("old-epoch"), Some(90), deadline, now),
            WaitDecision::Send("epoch")
        );

        // Same epoch & matching rev parks until timeout or bump.
        assert_eq!(
            wait_decision(&st, phone, 1, Some("new-epoch"), Some(0), deadline, now),
            WaitDecision::Wait(Duration::from_secs(900))
        );
        assert_eq!(
            wait_decision(&st, phone, 1, Some("new-epoch"), None, deadline, now),
            WaitDecision::Send("cursor")
        );
        assert_eq!(
            wait_decision(&st, phone, 1, Some("new-epoch"), Some(0), deadline, deadline),
            WaitDecision::Send("timeout")
        );

        st.latest_rev = 1;
        assert_eq!(
            wait_decision(&st, phone, 1, Some("new-epoch"), Some(0), deadline, now),
            WaitDecision::Wait(Duration::from_secs(900)),
            "a held routine revision does not release the waiter"
        );
        st.released_rev = 1;
        assert_eq!(
            wait_decision(&st, phone, 1, Some("new-epoch"), Some(0), deadline, now),
            WaitDecision::Send("rev")
        );

        // A newer wait from the same client supersedes its older parked one...
        assert_eq!(st.register_wait(phone), 2);
        assert_eq!(
            wait_decision(&st, phone, 1, Some("new-epoch"), Some(0), deadline, now),
            WaitDecision::Superseded
        );
        // ...but a second device's wait doesn't (they knocked each other off every second).
        let tablet = IpAddr::from([100, 64, 0, 3]);
        assert_eq!(st.register_wait(tablet), 3);
        assert_eq!(
            wait_decision(&st, phone, 2, Some("new-epoch"), Some(1), deadline, now),
            WaitDecision::Wait(Duration::from_secs(900))
        );
        assert_eq!(
            wait_decision(&st, tablet, 3, Some("new-epoch"), Some(1), deadline, now),
            WaitDecision::Wait(Duration::from_secs(900))
        );
        // A superseded wait ending leaves the newer one; the last one ending clears its entry.
        st.finish_wait(phone, 1);
        assert_eq!(st.latest_wait.get(&phone), Some(&2));
        st.finish_wait(phone, 2);
        st.finish_wait(tablet, 3);
        assert!(st.latest_wait.is_empty(), "entries outlive their waits");
        st.closed = true;
        assert_eq!(
            wait_decision(&st, phone, 2, Some("new-epoch"), Some(1), deadline, now),
            WaitDecision::Shutdown
        );

        // Shutdown wakes remaining waiter.
        st.closed = true;
        assert_eq!(
            wait_decision(&st, phone, 2, Some("new-epoch"), Some(0), deadline, now),
            WaitDecision::Shutdown
        );
    }

    #[test]
    fn parse_wait_query_clamps_hold_and_validates_epoch_and_rev() {
        let d = parse_wait_query(None);
        assert!(d.epoch.is_none() && d.rev.is_none() && d.hold_secs == DEFAULT_HOLD_SECS);

        let min = parse_wait_query(Some("epoch=abc&rev=42&hold=0"));
        assert_eq!(min.epoch.as_deref(), Some("abc"));
        assert_eq!(min.rev, Some(42));
        assert_eq!(min.hold_secs, 1);

        let clamped = parse_wait_query(Some(&format!("epoch={}&rev=bad&hold=999999", "e".repeat(65))));
        assert!(clamped.epoch.is_none());
        assert!(clamped.rev.is_none());
        assert_eq!(clamped.hold_secs, MAX_HOLD_SECS);
    }

    #[test]
    fn https_handle_enforces_bearer_auth_and_routes_requests() {
        let dir = std::env::temp_dir().join(format!("turzx-https-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let key_pem = dir.join("key.pem");
        let cert_pem = dir.join("cert.pem");
        let cert_der = dir.join("cert.der");
        let key_der = dir.join("key.der");
        let ok = std::process::Command::new("openssl")
            .args([
                "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
                "-nodes", "-days", "1", "-subj", "/CN=127.0.0.1",
                "-addext", "basicConstraints=CA:FALSE",
                "-addext", "subjectAltName=IP:127.0.0.1",
                "-addext", "keyUsage=digitalSignature",
                "-keyout", key_pem.to_str().unwrap(),
                "-out", cert_pem.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(ok.status.success(), "openssl req failed");
        assert!(
            std::process::Command::new("openssl")
                .args(["x509", "-in", cert_pem.to_str().unwrap(), "-outform", "DER", "-out", cert_der.to_str().unwrap()])
                .status().unwrap().success()
        );
        assert!(
            std::process::Command::new("openssl")
                .args(["pkcs8", "-topk8", "-nocrypt", "-in", key_pem.to_str().unwrap(), "-outform", "DER", "-out", key_der.to_str().unwrap()])
                .status().unwrap().success()
        );

        let cert_bytes = fs::read(&cert_der).unwrap();
        let key_bytes = fs::read(&key_der).unwrap();
        let _ = fs::remove_dir_all(&dir);

        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let server_cfg = Arc::new(
            ServerConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from(cert_bytes.clone())],
                    PrivatePkcs8KeyDer::from(key_bytes).into(),
                )
                .unwrap(),
        );
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(cert_bytes)).unwrap();
        let client_cfg = Arc::new(
            rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        );

        let shared = Arc::new(Shared::new("test-epoch".into()));
        let auth = b"Bearer deadbeef";

        let request = |raw_req: &str| -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let s_cfg = server_cfg.clone();
            let sh = shared.clone();
            let srv = std::thread::spawn(move || {
                let (sock, _) = listener.accept().unwrap();
                let _ = handle(sock, s_cfg, &sh, auth);
            });
            let sock = TcpStream::connect(addr).unwrap();
            let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
            let mut client = StreamOwned::new(
                rustls::ClientConnection::new(client_cfg.clone(), name).unwrap(),
                sock,
            );
            client.write_all(raw_req.as_bytes()).unwrap();
            client.flush().unwrap();
            let mut resp = String::new();
            let _ = client.read_to_string(&mut resp);
            srv.join().unwrap();
            resp
        };

        assert!(request("GET /v1/snapshot HTTP/1.1\r\nHost: x\r\n\r\n").starts_with("HTTP/1.1 401 Unauthorized"));
        assert!(request("GET /v1/snapshot HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer nope\r\n\r\n").starts_with("HTTP/1.1 401 Unauthorized"));
        assert!(request("POST /v1/snapshot HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer deadbeef\r\n\r\n").starts_with("HTTP/1.1 404 Not Found"));
        assert!(request("NOT_HTTP\r\n\r\n").starts_with("HTTP/1.1 400 Bad Request"));
        let ok_resp = request("GET /v1/snapshot HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer deadbeef\r\n\r\n");
        assert!(ok_resp.starts_with("HTTP/1.1 200 OK"));
        let (_, body) = ok_resp.split_once("\r\n\r\n").unwrap();
        let json: Value = serde_json::from_str(body).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["epoch"], "test-epoch");
    }

    #[test]
    fn tests_stay_out_of_the_users_event_log() {
        assert_eq!(event_log_dir(), None);
    }

    #[test]
    fn bridge_change_triggers_routine_revision_bump() {
        let mut st = WaitState::new("e-bridge".into());
        let t0 = Instant::now();
        let a = PathBuf::from("/tmp/c1.jsonl");
        let base = AgentFeedState {
            waiting: vec![],
            states: vec![(a.clone(), "working")],
            bridges: vec![],
        };
        assert_eq!(evaluate_agents(&mut st, base.clone(), t0), None);
        assert_eq!(
            evaluate_agents(&mut st, base, t0 + ROUTINE_DEBOUNCE),
            Some(AgentUpdate::RoutineHeld { rev: 1 })
        );

        let bridged = AgentFeedState {
            waiting: vec![],
            states: vec![(a.clone(), "working")],
            bridges: vec![(a, "session_01Live".into())],
        };
        let t1 = t0 + Duration::from_secs(10);
        assert_eq!(evaluate_agents(&mut st, bridged.clone(), t1), None);
        assert_eq!(
            evaluate_agents(&mut st, bridged, t1 + ROUTINE_DEBOUNCE),
            Some(AgentUpdate::RoutineHeld { rev: 2 })
        );
    }
}
