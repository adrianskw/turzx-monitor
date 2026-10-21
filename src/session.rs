//! Desktop session state: lock, screensaver and monitor power (Omarchy/Hyprland).

use crate::util::run;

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

fn hyprctl(what: &str) -> Vec<serde_json::Map<String, serde_json::Value>> {
    let out = output("hyprctl", &[what, "-j"]);
    let text = if out.is_empty() { "[]" } else { &out };
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|v| v.as_object().cloned())
            .collect(),
        _ => Vec::new(),
    }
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

/// Omarchy's screensaver is a terminal window with this class.
fn screensaver() -> bool {
    hyprctl("clients")
        .iter()
        .any(|c| c.get("class").and_then(|v| v.as_str()) == Some("org.omarchy.screensaver"))
}

fn monitors_off() -> bool {
    let mons = hyprctl("monitors");
    !mons.is_empty() && !mons.iter().any(|m| truthy(m.get("dpmsStatus"), true))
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
