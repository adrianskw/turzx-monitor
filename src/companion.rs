//! Opt-in, read-only HTTPS feed for the phone. Requests use the widgets' cached state.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

use crate::widget::{Opts, Widget};
use crate::widgets::{agents::Agents, ai_usage::AiUsage};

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
fn bind(addr: SocketAddr) -> TcpListener {
    const RETRY: Duration = Duration::from_secs(10);
    let mut waiting = false;
    loop {
        match TcpListener::bind(addr) {
            Ok(listener) => {
                crate::log::info(&format!("phone feed listening on {addr}"));
                return listener;
            }
            Err(e) if !waiting => {
                crate::log::warning(&format!("phone bind {addr}: {e}; retrying every 10 s"));
                waiting = true;
            }
            Err(_) => {}
        }
        std::thread::sleep(RETRY);
    }
}

pub(crate) fn config_path(preview: bool) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TURZX_PHONE_DIR") {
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

pub(crate) struct Companion(Arc<Mutex<Sources>>);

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
        let sources = Arc::new(Mutex::new(Sources::default()));
        let shared = sources.clone();
        let config = Arc::new(tls);
        std::thread::Builder::new()
            .name("turzx-phone".into())
            .spawn(move || {
                let listener = bind(addr);
                for socket in listener.incoming() {
                    match socket {
                        Ok(socket) => {
                            let _ = handle(socket, config.clone(), &shared, &authorization);
                        }
                        // A failed accept (aborted connection, out of descriptors) is transient:
                        // log it and keep serving instead of ending the phone feed for good.
                        Err(e) => {
                            crate::log::warning(&format!("phone accept: {e}"));
                            std::thread::sleep(std::time::Duration::from_millis(200));
                        }
                    }
                }
            })
            .map_err(|e| format!("phone listener: {e}"))?;
        Ok(Self(sources))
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
        *self.0.lock().unwrap() = sources;
    }
}

fn snapshot(sources: &Mutex<Sources>) -> Value {
    let sources = sources.lock().unwrap().clone();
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
        "usage": usage,
        "agents": agents.map(Agents::phone_agents),
    })
}

/// The phone feed's half of the event log the phone and watch apps keep (see android/README.md):
/// one tab-separated line per request in `$XDG_STATE_HOME/turzx/events.log` (wall-clock ms,
/// component, event, fields), rotated to `events.1.log` at 1 MB (about two weeks). Diagnostics only: errors are
/// ignored, and no token or body is written.
fn record_event(event: &str) {
    const MAX_BYTES: u64 = 1024 * 1024;
    let Some(dir) = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
    else {
        return;
    };
    let dir = dir.join("turzx");
    let path = dir.join("events.log");
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(&path, dir.join("events.1.log"));
    }
    let _ = fs::create_dir_all(&dir);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(format!("{millis}\tdesktop\t{event}\n").as_bytes());
    }
}

fn handle(
    socket: TcpStream,
    config: Arc<ServerConfig>,
    sources: &Mutex<Sources>,
    authorization: &[u8],
) -> io::Result<()> {
    let started = Instant::now();
    let timeout = Duration::from_secs(3);
    socket.set_write_timeout(Some(timeout))?;
    let conn = ServerConnection::new(config).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(conn, socket);
    let deadline = Instant::now() + timeout;
    let mut buffer = [0; 4096];
    let mut filled = 0;
    let status = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || filled == buffer.len() {
            return Ok(());
        }
        stream.sock.set_read_timeout(Some(remaining))?;
        let count = stream.read(&mut buffer[filled..])?;
        if count == 0 {
            return Ok(());
        }
        filled += count;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&buffer[..filled]) {
            Ok(httparse::Status::Partial) => continue,
            Err(_) => break "400 Bad Request",
            Ok(httparse::Status::Complete(_)) => {
                if request.method != Some("GET") || request.path != Some("/v1/snapshot") {
                    break "404 Not Found";
                }
                if !request.headers.iter().any(|header| {
                    header.name.eq_ignore_ascii_case("Authorization")
                        && bool::from(header.value.ct_eq(authorization))
                }) {
                    break "401 Unauthorized";
                }
                break "200 OK";
            }
        }
    };

    let (body, waiting) = if status == "200 OK" {
        let value = snapshot(sources);
        let waiting = value["agents"]["possibly_waiting"].as_i64().unwrap_or(-1);
        (value.to_string(), waiting)
    } else {
        ("{}".into(), -1)
    };
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}"
    )?;
    stream.conn.send_close_notify();
    let sent = stream.flush();
    record_event(&format!(
        "serve\tstatus={}\tbytes={length}\tms={}\twaiting={waiting}\tok={}",
        &status[..3],
        started.elapsed().as_millis(),
        sent.is_ok()
    ));
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_exports_all_providers_once() {
        for layout in ["compact5", "default", "dense-vertical"] {
            let path = crate::app::layout_path(layout, None);
            let cfg = crate::app::load_config(&path, true).unwrap();
            let visible: Vec<_> = cfg.slots.into_iter().map(|slot| slot.widget).collect();
            let hidden = missing_widgets(visible.iter());
            let companion = Companion(Arc::new(Mutex::new(Sources::default())));
            companion.set_widgets(visible.iter().chain(&hidden));
            let reading = snapshot(&companion.0);
            let mut ids: Vec<_> = reading["usage"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["id"].as_str().unwrap())
                .collect();
            ids.sort_unstable();
            assert_eq!(ids, ["agy", "claude", "codex"], "{layout}");
            assert!(reading["agents"].is_object(), "{layout}");
        }
    }
}
