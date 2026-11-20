//! What the Python version read through psutil: /proc and /sys, parsed the same way.

use std::collections::HashMap;

/// Per-CPU times (the cpuN lines of /proc/stat), in clock ticks: user, nice, system, idle,
/// iowait, irq, softirq, steal, guest, guest_nice (missing fields are 0).
pub fn cpu_times() -> Vec<[f64; 10]> {
    let Ok(stat) = std::fs::read_to_string("/proc/stat") else {
        return Vec::new();
    };
    stat.lines()
        .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .map(|l| {
            let mut t = [0.0; 10];
            for (slot, v) in t.iter_mut().zip(l.split_whitespace().skip(1)) {
                *slot = v.parse().unwrap_or(0.0);
            }
            t
        })
        .collect()
}

/// CPU usage between two counter snapshots of one core, or None when the counters went
/// backwards or didn't move.
pub fn core_percent(before: &[f64; 10], after: &[f64; 10]) -> Option<f64> {
    // Linux includes guest time in user/nice, so exclude the duplicate.
    let total = |t: &[f64; 10]| t.iter().sum::<f64>() - t[8] - t[9];
    let elapsed = total(after) - total(before);
    let idle = after[3] + after[4] - before[3] - before[4];
    if elapsed <= 0.0 || idle < 0.0 {
        return None;
    }
    Some((100.0 * (elapsed - idle) / elapsed).clamp(0.0, 100.0))
}

/// This process's anonymous resident memory (heap and stacks, not mapped files), in kB.
pub fn anon_kb() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("RssAnon:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()
}

/// hwmon temperature sensors by chip name: [(label, °C)].
pub fn temperatures() -> HashMap<String, Vec<(String, f64)>> {
    let mut out: HashMap<String, Vec<(String, f64)>> = HashMap::new();
    let Ok(dirs) = std::fs::read_dir("/sys/class/hwmon") else {
        return out;
    };
    for dir in dirs.flatten() {
        let p = dir.path();
        let Ok(name) = std::fs::read_to_string(p.join("name")) else {
            continue;
        };
        let Ok(files) = std::fs::read_dir(&p) else {
            continue;
        };
        let mut inputs: Vec<String> = files
            .flatten()
            .map(|f| f.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("temp") && n.ends_with("_input"))
            .collect();
        inputs.sort();
        for input in inputs {
            let Some(v) = std::fs::read_to_string(p.join(&input))
                .ok()
                .and_then(|s| s.trim().parse::<f64>().ok())
            else {
                continue;
            };
            let label = std::fs::read_to_string(p.join(input.replace("_input", "_label")))
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            out.entry(name.trim().to_string())
                .or_default()
                .push((label, v / 1000.0));
        }
    }
    out
}

pub struct Memory {
    pub total: f64,
    pub used: f64,
    pub percent: f64,
}

/// psutil.virtual_memory(): percent is (total - available) / total, to one decimal.
pub fn virtual_memory() -> Option<Memory> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let mut kv = HashMap::new();
    for line in info.lines() {
        let mut it = line.split_whitespace();
        if let (Some(k), Some(v)) = (it.next(), it.next()) {
            kv.insert(
                k.trim_end_matches(':').to_string(),
                v.parse::<f64>().unwrap_or(0.0) * 1024.0,
            );
        }
    }
    let get = |k: &str| kv.get(k).copied().unwrap_or(0.0);
    let total = get("MemTotal");
    let free = get("MemFree");
    let cached = get("Cached") + get("SReclaimable");
    let mut used = total - free - cached - get("Buffers");
    if used < 0.0 {
        used = total - free;
    }
    let avail = get("MemAvailable");
    let percent = if total > 0.0 {
        format!("{:.1}", (total - avail) / total * 100.0)
            .parse()
            .unwrap_or(0.0)
    } else {
        0.0
    };
    Some(Memory {
        total,
        used,
        percent,
    })
}

/// Bytes received and sent per interface (/proc/net/dev).
pub fn net_counters() -> HashMap<String, (f64, f64)> {
    let mut out = HashMap::new();
    let Ok(dev) = std::fs::read_to_string("/proc/net/dev") else {
        return out;
    };
    for line in dev.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let f: Vec<f64> = rest
            .split_whitespace()
            .map(|v| v.parse().unwrap_or(0.0))
            .collect();
        if f.len() >= 9 {
            out.insert(name.trim().to_string(), (f[0], f[8]));
        }
    }
    out
}
