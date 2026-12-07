//! CPU load per core, temperature and package power, with a history graph.

use std::any::Any;
use std::collections::VecDeque;
use std::sync::Mutex;

use crate::img::Rgb;
use crate::sys;
use crate::theme::{
    self, D, ICON_BOX, Rolling, bold, headline_centre, headline_y, pct_text, px, regular,
    temp_text, watts_text,
};
use crate::util::mono;
use crate::widget::{Opts, Widget, interval, smooth};

/// Python's floor division for ints.
pub fn fdiv(a: i64, b: i64) -> i64 {
    a.div_euclid(b) - if b < 0 && a.rem_euclid(b) != 0 { 1 } else { 0 }
}

struct State {
    history: VecDeque<f64>,
    cores: Vec<f64>,
    total: f64,
    temp: Option<f64>,
    power: Option<f64>,
    energy: Option<(f64, u64)>,
    avg_total: Rolling,
    avg_temp: Rolling,
    avg_power: Rolling,
    core_avg: Vec<Rolling>,
    graph_avg: Rolling,
    cpu_times: Option<Vec<[f64; 10]>>,
    ram_pct: Option<f64>,
    ram_avg: Rolling,
}

pub struct Cpu {
    opts: Opts,
    interval: f64,
    core_step: f64,
    n: usize,
    ram_mode: Option<String>,
    state: Mutex<State>,
}

impl Cpu {
    pub fn new(opts: Opts) -> Result<Cpu, String> {
        if opts.truthy("ram_bar", false) || opts.truthy("ram_pct", false) {
            return Err("CPU RAM options were removed; use a memory widget".into());
        }
        let err = || "core_step must be between 0.1 and 100".to_string();
        if matches!(opts.get("core_step"), Some(toml::Value::Boolean(_))) {
            return Err(err());
        }
        let core_step = opts.try_num("core_step", 5.0).map_err(|_| err())?;
        if !core_step.is_finite() || !(0.1..=100.0).contains(&core_step) {
            return Err(err());
        }
        let interval = interval(&opts, 1.0)?;
        // displayed numbers are rolling means over `smooth` seconds
        let n = smooth(&opts, "smooth", interval, 2.0)?;
        // the graph is smoothed too (`graph_smooth` seconds, 0 = raw samples)
        let g = smooth(&opts, "graph_smooth", interval, 2.0)
            .map_err(|_| "graph_smooth must be a finite number >= 0 seconds".to_string())?;
        let active_theme = theme::current();
        active_theme.role(opts.str_or("color", "accent"))?;
        active_theme.role(opts.str_or("ram_color", "cyan"))?;
        if matches!(opts.get("watt_digits"), Some(v) if !matches!(v, toml::Value::Integer(n) if (1..=6).contains(n))) {
            return Err("watt_digits must be an integer between 1 and 6".into());
        }
        // ram = "column": icon over a vertical RAM bar at the card's right edge;
        // ram = "bar": a full-width RAM bar under the core bars;
        // ram = "inline": a RAM bar in the headline, between the icon and the readings, with
        // the graph under the headline instead of behind it. Unset: no RAM here.
        let ram_mode = match opts.get("ram") {
            None => None,
            Some(toml::Value::String(s)) if ["column", "bar", "inline"].contains(&s.as_str()) => {
                Some(s.clone())
            }
            Some(_) => return Err(r#"ram must be "column", "bar" or "inline""#.into()),
        };
        Ok(Cpu {
            interval,
            core_step,
            n,
            ram_mode,
            state: Mutex::new(State {
                history: VecDeque::from(vec![0.0; 60]),
                cores: Vec::new(),
                total: 0.0,
                temp: None,
                power: None,
                energy: None,
                avg_total: Rolling::new(n),
                avg_temp: Rolling::new(n),
                avg_power: Rolling::new(n),
                core_avg: Vec::new(),
                graph_avg: Rolling::new(g),
                cpu_times: Some(sys::cpu_times()),
                ram_pct: None,
                ram_avg: Rolling::new(n),
            }),
            opts,
        })
    }

    fn rapl_max_range() -> Option<u64> {
        static MAX_UJ: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
        *MAX_UJ.get_or_init(|| {
            std::fs::read_to_string("/sys/class/powercap/intel-rapl:0/max_energy_range_uj")
                .ok()?
                .trim()
                .parse()
                .ok()
        })
    }

    /// Package power from RAPL energy counter deltas (works for AMD and Intel).
    fn read_power(s: &mut State) -> Option<f64> {
        let uj: u64 = std::fs::read_to_string("/sys/class/powercap/intel-rapl:0/energy_uj")
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let now = mono();
        let mut power = None;
        if let Some((t0, e0)) = s.energy
            && now > t0
        {
            let max = if uj < e0 { Self::rapl_max_range() } else { None };
            power = energy_used(e0, uj, max).map(|j| j / (now - t0));
        }
        s.energy = Some((now, uj));
        power
    }

    /// Group only when needed; preserve isolated hot cores with a group maximum.
    fn visible_cores(cores: &[f64], limit: usize) -> Vec<f64> {
        if cores.len() <= limit {
            return cores.to_vec();
        }
        let n = cores.len();
        (0..limit)
            .map(|i| {
                cores[i * n / limit..(i + 1) * n / limit]
                    .iter()
                    .cloned()
                    .fold(f64::MIN, f64::max)
            })
            .collect()
    }

    fn draw_dense(&self, d: &mut D, w: f64, h: f64, color: Rgb, s: &State) {
        let o = &self.opts;
        let pad = d.t.pad as f64;
        let muted = d.t.muted;
        d.text(
            pad,
            7.0,
            o.str_or("label", "\u{F0EE0}"),
            &regular(28.0),
            muted,
        );
        let temp = match s.temp {
            Some(t) => format!("{}{}", theme::f0(t), o.str_or("temp_unit", "°")),
            None => "—".into(),
        };
        let mut fields = vec![
            (format!("{}%", theme::f0(s.total)), color),
            (
                temp,
                d.t.threshold_color(s.temp, o.num("temp_warn", 75.0), o.num("temp_crit", 85.0)),
            ),
        ];
        if o.truthy("power", true) {
            let watts = s.power.map_or("—".into(), |p| format!("{}W", theme::f0(p)));
            fields.push((
                watts,
                d.t.threshold_color(
                    s.power,
                    o.num("power_warn", 60.0),
                    o.num("power_crit", 80.0),
                ),
            ));
        }
        d.fields_right(w - pad, 8.0, &fields, &bold(27.0), " ");
        let history: Vec<f64> = s.history.iter().copied().collect();
        d.sparkline(
            pad,
            h - 30.0,
            w - 2.0 * pad,
            9.0,
            &history,
            100.0,
            Some(color),
            true,
        );
        // Keep each core bar positive even on machines with many logical cores.
        let limit = fdiv(w as i64 - 2 * d.t.pad as i64, 7).max(1) as usize;
        let cores = Self::visible_cores(&s.cores, limit);
        if !cores.is_empty() {
            let slot = (w - 2.0 * pad) / cores.len() as f64;
            for (i, pct) in cores.iter().enumerate() {
                d.bar(
                    pad + i as f64 * slot,
                    h - 14.0,
                    slot - 3.0,
                    7.0,
                    *pct,
                    Some(color),
                    10.0,
                );
            }
        }
    }
}

impl Widget for Cpu {
    fn kind(&self) -> &'static str {
        "cpu"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        let current = sys::cpu_times();
        let ram = if self.ram_mode.is_some() {
            sys::virtual_memory()
        } else {
            None
        };
        let temps = sys::temperatures();
        let mut s = self.state.lock().unwrap();
        let previous = s.cpu_times.replace(current.clone());
        if let Some(previous) = previous.filter(|p| p.len() == current.len() && !current.is_empty())
        {
            let raw: Vec<Option<f64>> = previous
                .iter()
                .zip(&current)
                .map(|(b, a)| sys::core_percent(b, a))
                .collect();
            let valid: Vec<f64> = raw.iter().flatten().copied().collect();
            if !valid.is_empty() {
                if s.core_avg.len() != raw.len() {
                    s.core_avg = (0..raw.len()).map(|_| Rolling::new(self.n)).collect();
                }
                // A core can read None for one tick (the kernel's per-core iowait accounting
                // can briefly dip when a waiting task migrates); keep that core's last value
                // instead of freezing the whole graph on it.
                s.cores = s
                    .core_avg
                    .iter_mut()
                    .zip(&raw)
                    .map(|(avg, v)| match v {
                        Some(v) => avg.add(*v),
                        None => avg.current(),
                    })
                    .collect();
                let total = valid.iter().sum::<f64>() / valid.len() as f64;
                let g = s.graph_avg.add(total);
                s.history.pop_front();
                s.history.push_back(g);
                s.total = s.avg_total.add(total);
            }
        }
        let chip = temps
            .get("k10temp")
            .filter(|v| !v.is_empty())
            .or_else(|| temps.get("coretemp"));
        let temp = chip.and_then(|v| {
            v.iter()
                .find(|(l, _)| l == "Tctl" || l == "Package id 0")
                .map(|(_, t)| *t)
        });
        s.temp = temp.map(|t| s.avg_temp.add(t));
        if let Some(ram) = ram {
            s.ram_pct = Some(s.ram_avg.add(ram.percent));
        }
        if self.opts.truthy("power", true) {
            if let Some(power) = Self::read_power(&mut s) {
                s.power = Some(s.avg_power.add(power));
            }
        } else {
            s.power = None;
        }
    }

    fn sample(&self) {
        let mut s = self.state.lock().unwrap();
        s.total = 37.0;
        s.temp = Some(56.0);
        s.power = Some(42.0);
        s.cores = vec![
            18.0, 45.0, 32.0, 62.0, 24.0, 57.0, 38.0, 74.0, 21.0, 49.0, 35.0, 55.0,
        ];
        s.ram_pct = self.ram_mode.as_ref().map(|_| 62.5);
        s.history = (0..60)
            .map(|i| 32.0 + 12.0 * (i as f64 / 5.0).sin() + i as f64 / 8.0)
            .collect();
    }

    fn history(&self) -> Option<Vec<f64>> {
        Some(self.state.lock().unwrap().history.iter().copied().collect())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        d.card(w, h, None);
        let o = &self.opts;
        let s = self.state.lock().unwrap();
        let color = d.role(o.str_or("color", "accent"));
        let (wf, hf) = (w as f64, h as f64);
        if o.is("style", "dense") {
            self.draw_dense(d, wf, hf, color, &s);
            return;
        }
        let ram_color = d.role(o.str_or("ram_color", "cyan"));
        let column: i64 = if self.ram_mode.as_deref() == Some("column") {
            30
        } else {
            0
        }; // RAM column width
        let right = w as i64 - column - if column != 0 { 8 } else { 0 }; // everything else ends here
        let show_cores = o.truthy("cores", true); // false: no per-core bars (a RAM bar takes their row)
        let rows = (self.ram_mode.as_deref() == Some("bar")) as i64 + show_cores as i64; // bar rows along the bottom
        let strip = if rows != 0 {
            h as i64 - 24 * rows
        } else {
            h as i64 - 4
        }; // no bars: the graph fills the card
        let size = o.num("size", 30.0);
        let label = o.str_or("label", "CPU");
        let mut fields = vec![(pct_text(s.total), color)];
        if let Some(t) = s.temp {
            fields.push((
                temp_text(t, o.str_or("temp_unit", "°C")),
                d.t.threshold_color(s.temp, o.num("temp_warn", 75.0), o.num("temp_crit", 85.0)),
            ));
        }
        if let (Some(p), true) = (s.power, o.truthy("power", true)) {
            fields.push((
                watts_text(p, o.int("watt_digits", 2) as u32),
                d.t.threshold_color(
                    s.power,
                    o.num("power_warn", 60.0),
                    o.num("power_crit", 80.0),
                ),
            ));
        }
        let history: Vec<f64> = s.history.iter().copied().collect();
        if self.ram_mode.as_deref() == Some("inline") {
            let y = headline_y(&d.t, size);
            d.stat_line(wf, y, label, &fields, size, " ");
            if let Some(ram) = s.ram_pct {
                d.graph_with_bar(
                    wf, hf, size, &history, color, ram, ram_color, &fields, y, " ",
                );
            }
            return;
        }
        // Every bar the same whole number of pixels, a multiple of the step count so each
        // `core_step` % fills the same number of pixels; leftover space goes evenly into
        // the gaps (at least 2 px), the rest to the two ends.
        let pad = d.t.pad as i64;
        let span = right - 2 * pad;
        // Reserve at least two pixels per bar so moderate load remains visible.
        let cores = Self::visible_cores(&s.cores, fdiv(span, 4).max(1) as usize);
        let step = self.core_step;
        let (mut n, steps, min_gap) = (
            cores.len().max(1) as i64,
            theme::pyround(100.0 / step) as i64,
            2,
        );
        let available = fdiv(span - min_gap * (n - 1), n).max(1);
        let mut bw = fdiv(available, steps) * steps;
        if bw == 0 {
            bw = available;
        }
        let mut gap = if n > 1 { fdiv(span - bw * n, n - 1) } else { 0 };
        let mut x = pad + fdiv(span - bw * n - gap * (n - 1), 2);
        if !show_cores {
            // nothing to line up with: graph and RAM bar use the full width
            (n, bw, gap, x) = (1, span, 0, pad);
        }
        // history graph faintly behind the headline, spanning exactly the core bars' extent,
        // then the headline over it
        d.sparkline(
            x as f64,
            6.0,
            (bw * n + gap * (n - 1)) as f64,
            (strip - 12) as f64,
            &history,
            100.0,
            Some(color),
            true,
        );
        d.stat_line(right as f64, 6.0, label, &fields, size, " ");
        if show_cores {
            for (i, pct) in cores.iter().enumerate() {
                d.bar(
                    (x + i as i64 * (bw + gap)) as f64,
                    strip as f64,
                    bw as f64,
                    14.0,
                    *pct,
                    Some(color),
                    step,
                );
            }
        }
        let Some(ram) = s.ram_pct else { return };
        if column != 0 {
            // icon level with the headline, bar down to the core bars' bottom edge
            let cx = (w as i64 - pad) as f64 - column as f64 / 2.0 + 6.0;
            let cy = headline_centre(6.0, size);
            d.glyph_icon(
                cx,
                cy,
                o.str_or("ram_label", "\u{F061A}"),
                ICON_BOX.min((column - 4) as f64),
                None,
                true,
            );
            let top = px(cy + ICON_BOX / 2.0 + 8.0);
            d.vbar(
                px(cx - 7.0) as f64,
                top as f64,
                14.0,
                (strip as i32 + 14 - top) as f64,
                ram,
                ram_color,
                1.0,
            );
        } else {
            // under the core bars, spanning exactly their extent
            d.bar(
                x as f64,
                hf - 24.0,
                (bw * n + gap * (n - 1)) as f64,
                14.0,
                ram,
                Some(ram_color),
                1.0,
            );
        }
    }
}

/// Joules between two readings of a RAPL energy counter (microjoules). The counter wraps at
/// `max` (`max_energy_range_uj`) every few minutes at full load; a wrap without a known range
/// gives nothing rather than a negative or huge reading.
fn energy_used(before: u64, after: u64, max: Option<u64>) -> Option<f64> {
    let uj = if after >= before {
        after - before
    } else {
        max.filter(|&m| m > before)? - before + after
    };
    Some(uj as f64 / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::img::Image;

    fn opts(src: &str) -> Opts {
        Opts(toml::from_str(src).unwrap())
    }

    #[test]
    fn package_energy_survives_the_counter_wrapping() {
        assert_eq!(energy_used(1_000_000, 31_000_000, None), Some(30.0));
        let max = 262_143_328_850; // a Zen 4's range, about 262 kJ
        assert_eq!(energy_used(max - 5_000_000, 20_000_000, Some(max)), Some(25.0));
        assert_eq!(energy_used(max - 5_000_000, 20_000_000, None), None, "range unknown");
        assert_eq!(energy_used(9_000_000, 1_000_000, Some(5_000_000)), None, "range below the reading");
    }

    #[test]
    fn cpu_option_validation_rejects_removed_ram_bad_steps_and_bad_watts() {
        for bad in [
            "ram_bar = true",
            "ram_pct = true",
            "core_step = 0",
            "core_step = 1e-310",
            "core_step = 101",
            "core_step = true",
            "watt_digits = 0",
            "watt_digits = 7",
            "watt_digits = \"2\"",
            "ram = \"side\"",
            "color = \"nope\"",
            "ram_color = \"nope\"",
        ] {
            assert!(Cpu::new(opts(bad)).is_err(), "{bad}");
        }
        assert!(Cpu::new(opts("core_step = 0.1\nwatt_digits = 3\nram = \"inline\"")).is_ok());
    }

    #[test]
    fn visible_cores_preserves_single_hot_thread_when_grouped() {
        let mut cores = vec![5.0; 32];
        cores[27] = 98.0;
        let vis = Cpu::visible_cores(&cores, 8);
        assert_eq!(vis.len(), 8);
        assert!(vis.contains(&98.0));
        assert_eq!(fdiv(23, 5), 4);
        assert_eq!(fdiv(-2, 5), -1);
    }

    #[test]
    fn cpu_renders_all_ram_modes_and_dense_without_reallocating() {
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        for cfg in ["", "ram = \"inline\"", "ram = \"column\"", "ram = \"bar\"", "style = \"dense\""] {
            let c = Cpu::new(opts(cfg)).unwrap();
            c.sample();
            assert_eq!(c.history().map(|h| h.len()), Some(60));
            let mut im = Image::rgb(314, 90, [0, 0, 0]);
            c.draw(&mut D::on(&mut im, false), 314, 90);
            assert!(im.data.iter().any(|&v| v > 0), "{cfg}");
        }
    }
}
