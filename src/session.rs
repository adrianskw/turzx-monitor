//! Desktop session state: lock, screensaver and monitor power (Omarchy/Hyprland).
//!
//! Queries Hyprland directly over its UNIX IPC socket (`j/monitors`, `j/clients`) to avoid
//! spawning `hyprctl` subprocesses every 2 seconds, falling back to `hyprctl` only if the
//! socket is unavailable.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::util::run;

const SOCKET_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_IPC_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    On,
    Dim,
    Off,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::On => "on",
            Mode::Dim => "dim",
            Mode::Off => "off",
        }
    }
}

fn output(cmd: &str, args: &[&str]) -> String {
    run(cmd, args, 3.0, None, None)
        .map(|(s, _)| s.trim().to_string())
        .unwrap_or_default()
}

fn locked() -> bool {
    output("omarchy-shell", &["lock", "isLocked"]) == "true" // -q would also suppress the answer
}

fn hypr_socket_path() -> Option<PathBuf> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let path = PathBuf::from(runtime)
        .join("hypr")
        .join(sig)
        .join(".socket.sock");
    path.exists().then_some(path)
}

fn hypr_ipc_query(socket_path: &Path, request: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket_path).ok()?;
    let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
    stream.write_all(request.as_bytes()).ok()?;
    let mut out = Vec::with_capacity(4096);
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() + n > MAX_IPC_BYTES {
                    return None;
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    String::from_utf8(out).ok()
}

fn parse_json_array(raw: &str) -> Vec<serde_json::Map<String, serde_json::Value>> {
    let text = raw.trim();
    if text.is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|v| v.as_object().cloned())
            .collect(),
        _ => Vec::new(),
    }
}

fn hyprctl(what: &str) -> Vec<serde_json::Map<String, serde_json::Value>> {
    let raw = hypr_socket_path()
        .and_then(|p| hypr_ipc_query(&p, &format!("j/{what}")))
        .unwrap_or_else(|| output("hyprctl", &[what, "-j"]));
    parse_json_array(&raw)
}

fn truthy(v: Option<&serde_json::Value>, default: bool) -> bool {
    match v {
        None => default,
        Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(serde_json::Value::Array(a)) => !a.is_empty(),
        Some(serde_json::Value::Object(o)) => !o.is_empty(),
    }
}

fn screensaver_from(clients: &[serde_json::Map<String, serde_json::Value>]) -> bool {
    clients
        .iter()
        .any(|c| c.get("class").and_then(|v| v.as_str()) == Some("org.omarchy.screensaver"))
}

/// Omarchy's screensaver is a terminal window with this class.
fn screensaver() -> bool {
    screensaver_from(&hyprctl("clients"))
}

fn monitors_off_from(mons: &[serde_json::Map<String, serde_json::Value>]) -> bool {
    !mons.is_empty() && !mons.iter().any(|m| truthy(m.get("dpmsStatus"), true))
}

fn monitors_off() -> bool {
    monitors_off_from(&hyprctl("monitors"))
}

pub fn mode() -> Mode {
    if locked() || monitors_off() {
        return Mode::Off;
    }
    if screensaver() {
        return Mode::Dim;
    }
    Mode::On
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn hypr_ipc_reads_json_over_unix_socket() {
        let dir = std::env::temp_dir().join(format!("turzx-ipc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join(".socket.sock");
        let listener = UnixListener::bind(&sock).unwrap();

        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut req = [0u8; 64];
            let n = conn.read(&mut req).unwrap();
            assert_eq!(&req[..n], b"j/monitors");
            conn.write_all(br#"[{"name":"DP-1","dpmsStatus":false}]"#)
                .unwrap();
        });

        let raw = hypr_ipc_query(&sock, "j/monitors").unwrap();
        server.join().unwrap();
        let mons = parse_json_array(&raw);
        assert_eq!(mons.len(), 1);
        assert!(!truthy(mons[0].get("dpmsStatus"), true));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn monitors_off_requires_non_empty_list_with_all_dpms_false() {
        assert!(!monitors_off_from(&[]));
        let mixed = parse_json_array(r#"[{"dpmsStatus":true},{"dpmsStatus":false}]"#);
        assert!(!monitors_off_from(&mixed));
        let off = parse_json_array(r#"[{"dpmsStatus":false},{"dpmsStatus":0}]"#);
        assert!(monitors_off_from(&off));
        let missing = parse_json_array(r#"[{"name":"DP-1"}]"#);
        assert!(!monitors_off_from(&missing));
    }

    #[test]
    fn screensaver_matches_only_exact_omarchy_window_class() {
        assert!(screensaver_from(&parse_json_array(
            r#"[{"class":"org.omarchy.screensaver"}]"#
        )));
        assert!(!screensaver_from(&parse_json_array(
            r#"[{"class":"org.omarchy.screensaver2"},{"class":""},{}]"#
        )));
    }

    #[test]
    fn hypr_ipc_rejects_oversized_or_invalid_utf8_payloads() {
        let dir = std::env::temp_dir().join(format!("turzx-ipc-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join(".socket.sock");
        let listener = UnixListener::bind(&sock).unwrap();

        let big = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut req = [0u8; 32];
            let _ = conn.read(&mut req);
            let chunk = vec![b'a'; 65536];
            for _ in 0..=MAX_IPC_BYTES / 65536 {
                if conn.write_all(&chunk).is_err() {
                    break;
                }
            }
        });
        assert_eq!(hypr_ipc_query(&sock, "j/clients"), None);
        big.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
