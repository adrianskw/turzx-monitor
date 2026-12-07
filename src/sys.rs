//! What the Python version read through psutil: /proc and /sys, parsed the same way.

use std::collections::HashMap;

/// Per-CPU times (the cpuN lines of /proc/stat), in clock ticks: user, nice, system, idle,
/// iowait, irq, softirq, steal, guest, guest_nice (missing fields are 0).
pub fn parse_cpu_times(stat: &str) -> Vec<[f64; 10]> {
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

pub fn cpu_times() -> Vec<[f64; 10]> {
    let Ok(stat) = std::fs::read_to_string("/proc/stat") else {
        return Vec::new();
    };
    parse_cpu_times(&stat)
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

pub fn parse_anon_kb(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("RssAnon:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()
}

/// This process's anonymous resident memory (heap and stacks, not mapped files), in kB.
pub fn anon_kb() -> Option<u64> {
    parse_anon_kb(&std::fs::read_to_string("/proc/self/status").ok()?)
}

/// hwmon temperature sensors by chip name under `root`: [(label, °C)].
pub fn read_temperatures_at(root: &std::path::Path) -> HashMap<String, Vec<(String, f64)>> {
    let mut out: HashMap<String, Vec<(String, f64)>> = HashMap::new();
    let Ok(dirs) = std::fs::read_dir(root) else {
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

/// hwmon temperature sensors by chip name: [(label, °C)].
pub fn temperatures() -> HashMap<String, Vec<(String, f64)>> {
    read_temperatures_at(std::path::Path::new("/sys/class/hwmon"))
}

pub struct Memory {
    pub total: f64,
    pub used: f64,
    pub percent: f64,
}

pub fn parse_meminfo(info: &str) -> Memory {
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
    Memory {
        total,
        used,
        percent,
    }
}

/// psutil.virtual_memory(): percent is (total - available) / total, to one decimal.
pub fn virtual_memory() -> Option<Memory> {
    Some(parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?))
}

pub fn parse_net_dev(dev: &str) -> HashMap<String, (f64, f64)> {
    let mut out = HashMap::new();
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

/// Bytes received and sent per interface (/proc/net/dev).
pub fn net_counters() -> HashMap<String, (f64, f64)> {
    let Ok(dev) = std::fs::read_to_string("/proc/net/dev") else {
        return HashMap::new();
    };
    parse_net_dev(&dev)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_times_and_core_percent_exclude_duplicate_guest_ticks_and_handle_rollbacks() {
        let sample = "\
cpu  100 20 30 400 10 0 5 0 15 5
cpu0 100 20 30 400 10 0 5 0 15 5
cpu1 50 0 10 100
";
        let cores = parse_cpu_times(sample);
        assert_eq!(cores.len(), 2);
        assert_eq!(cores[0], [100.0, 20.0, 30.0, 400.0, 10.0, 0.0, 5.0, 0.0, 15.0, 5.0]);
        assert_eq!(cores[1], [50.0, 0.0, 10.0, 100.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);

        let before = cores[0];
        let after = [140.0, 20.0, 40.0, 450.0, 10.0, 0.0, 5.0, 0.0, 30.0, 5.0];
        // total excludes guest (15+5 -> 30+5): before=565, after=665, elapsed=100, idle_delta=50 -> 50%
        assert_eq!(core_percent(&before, &after), Some(50.0));
        assert_eq!(core_percent(&before, &before), None);
        let rollback = [90.0, 20.0, 30.0, 400.0, 10.0, 0.0, 5.0, 0.0, 15.0, 5.0];
        assert_eq!(core_percent(&before, &rollback), None);
    }

    #[test]
    fn meminfo_and_anon_kb_match_psutil_formulas() {
        let info = "\
MemTotal:       10000 kB
MemFree:         2000 kB
MemAvailable:    5000 kB
Buffers:          500 kB
Cached:          1000 kB
SReclaimable:     500 kB
";
        let m = parse_meminfo(info);
        assert_eq!(m.total, 10000.0 * 1024.0);
        assert_eq!(m.used, 6000.0 * 1024.0);
        assert_eq!(m.percent, 50.0);

        let neg_used = "\
MemTotal:       1000 kB
MemFree:         200 kB
MemAvailable:    700 kB
Buffers:         500 kB
Cached:          500 kB
";
        let m2 = parse_meminfo(neg_used);
        assert_eq!(m2.used, 800.0 * 1024.0);

        assert_eq!(parse_anon_kb("Name:\tturzx\nRssAnon:\t   42168 kB\n"), Some(42168));
        assert_eq!(parse_anon_kb("Name:\tturzx\n"), None);
    }

    #[test]
    fn net_dev_and_hwmon_parsers_handle_colons_and_multi_sensor_chips() {
        let dev = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets
    lo: 100 1 0 0 0 0 0 0 200 1 0 0 0 0 0 0
 wlan0:12345 10 0 0 0 0 0 0 67890 10 0 0 0 0 0 0
";
        let net = parse_net_dev(dev);
        assert_eq!(net.get("lo"), Some(&(100.0, 200.0)));
        assert_eq!(net.get("wlan0"), Some(&(12345.0, 67890.0)));

        let dir = std::env::temp_dir().join(format!("turzx_hwmon_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let chip = dir.join("hwmon0");
        std::fs::create_dir_all(&chip).unwrap();
        std::fs::write(chip.join("name"), "k10temp\n").unwrap();
        std::fs::write(chip.join("temp1_input"), "54321\n").unwrap();
        std::fs::write(chip.join("temp1_label"), "Tctl\n").unwrap();
        std::fs::write(chip.join("temp2_input"), "notanumber\n").unwrap();
        let temps = read_temperatures_at(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            temps.get("k10temp"),
            Some(&vec![("Tctl".to_string(), 54.321)])
        );
    }
}
