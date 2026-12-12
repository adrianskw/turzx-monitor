//! System RAM usage, and network throughput.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use crate::sys;
use crate::theme::{
    D, ICON_BOX, Rolling, bold, headline_centre, human_bytes, pct_text, px, regular,
};
use crate::util::mono;
use crate::widget::{Opts, Widget, interval, smooth};

struct Ram {
    percent: f64,
    used: f64,
    total: f64,
}

pub struct Memory {
    opts: Opts,
    interval: f64,
    avg: Mutex<Rolling>,
    ram: Mutex<Option<Ram>>,
}

impl Memory {
    pub fn new(opts: Opts) -> Result<Memory, String> {
        crate::theme::current().role(opts.str_or("color", "cyan"))?;
        for (name, default) in [("size", 30.0), ("detail_size", 18.0)] {
            let err = || format!("{name} must be positive");
            if matches!(opts.get(name), Some(toml::Value::Boolean(_))) {
                return Err(err());
            }
            let val = opts.try_num(name, default).map_err(|_| err())?;
            if !val.is_finite() || val <= 0.0 {
                return Err(err());
            }
        }
        let interval = interval(&opts, 2.0)?;
        let n = smooth(&opts, "smooth", interval, 2.0)?;
        Ok(Memory {
            opts,
            interval,
            avg: Mutex::new(Rolling::new(n)),
            ram: Mutex::new(None),
        })
    }
}

impl Widget for Memory {
    fn kind(&self) -> &'static str {
        "memory"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        let Some(m) = sys::virtual_memory() else {
            return;
        };
        // displayed percent is a rolling mean (`smooth` seconds)
        let percent = self.avg.lock().unwrap().add(m.percent);
        *self.ram.lock().unwrap() = Some(Ram {
            percent,
            used: m.used,
            total: m.total,
        });
    }

    fn sample(&self) {
        let gib = crate::sample::GIB;
        *self.ram.lock().unwrap() = Some(Ram {
            percent: 62.5,
            used: 20.0 * gib,
            total: 32.0 * gib,
        });
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        d.card(w, h, None);
        let ram = self.ram.lock().unwrap();
        let Some(ram) = ram.as_ref() else { return };
        let o = &self.opts;
        let (w, h) = (w as f64, h as f64);
        let pad = d.t.pad as f64;
        let (text, muted) = (d.t.text, d.t.muted);
        let pct = ram.percent;
        let color = d.role(o.str_or("color", "cyan"));
        let used_total = format!(
            "{}/{}",
            human_bytes(ram.used, "", "B"),
            human_bytes(ram.total, "", "B")
        );
        match o.str("style") {
            Some("dense") => {
                d.text(
                    pad,
                    7.0,
                    o.str_or("label", "\u{F035B}"),
                    &regular(28.0),
                    muted,
                );
                d.text_right(
                    w - pad,
                    8.0,
                    &format!("{}%", crate::theme::f0(pct)),
                    &bold(27.0),
                    color,
                );
                d.text_right(w - pad, h - 32.0, &used_total, &bold(13.0), muted);
                d.bar(pad, h - 14.0, w - 2.0 * pad, 7.0, pct, Some(color), 1.0);
            }
            Some("vertical") => {
                // narrow card: icon on top, bar filling bottom-up; icon level with the
                // CPU/GPU icons (same size, centred on their headline digits)
                let label = o.str_or("label", "\u{F061A}");
                let cy = headline_centre(6.0, 30.0);
                let box_ = (o.int("size", ICON_BOX as i64) as f64).min(w - 12.0);
                d.glyph_icon(w / 2.0, cy, label, box_, None, true);
                let bw = o.int("bar_width", 14) as f64;
                let top = px(cy + box_ / 2.0 + 10.0) as f64;
                d.vbar((w - bw) / 2.0, top, bw, h - 10.0 - top, pct, color, 1.0);
            }
            Some("card") => {
                // no graph: headline, then used/total and bar at the bottom
                d.stat_line(
                    w,
                    6.0,
                    o.str_or("label", "RAM"),
                    &[(pct_text(pct), color)],
                    o.int("size", 30) as f64,
                    " ",
                );
                d.usage_bar(
                    w,
                    h,
                    pct,
                    ram.used,
                    ram.total,
                    color,
                    o.truthy("mem_numbers", true),
                );
            }
            Some("strip") => {
                // one line: label, %, bar, used/total
                let f = bold(o.int("size", 26) as f64);
                let df = bold(o.int("detail_size", 18) as f64);
                let label = o.str_or("label", "RAM");
                let (_, y0, _, y1) = f.bbox("99%");
                let ty = h / 2.0 - (y0 + y1) / 2.0;
                d.text(pad, ty, label, &f, muted);
                let pct_right = pad + f.length(&format!("{label} 99%"));
                d.text_right(pct_right, ty, &pct_text(pct), &f, color);
                let (_, dy0, _, dy1) = df.bbox(&used_total);
                d.text_right(w - pad, h / 2.0 - (dy0 + dy1) / 2.0, &used_total, &df, text);
                let bar_right = w
                    - pad
                    - df.length(&format!("99.9G/{}", human_bytes(ram.total, "", "B")))
                    - 12.0;
                d.bar(
                    pct_right + 14.0,
                    h / 2.0 - 7.0,
                    bar_right - pct_right - 14.0,
                    14.0,
                    pct,
                    Some(color),
                    1.0,
                );
            }
            _ => {
                d.stat_line(
                    w,
                    6.0,
                    o.str_or("label", "RAM"),
                    &[(pct_text(pct), color)],
                    o.num("size", 30.0),
                    " ",
                );
                // used/total in the gap under the headline; bar gets the full width
                if o.truthy("mem_numbers", true) {
                    d.text_right(
                        w - pad,
                        40.0,
                        &used_total,
                        &bold(o.int("detail_size", 18) as f64),
                        text,
                    );
                }
                d.bar(pad, h - 24.0, w - 2.0 * pad, 14.0, pct, Some(color), 1.0);
            }
        }
    }
}

/// Throughput for one interface (or all physical ones). Rates are averaged over a few
/// samples and never drop below the K unit, so idle chatter doesn't make the numbers
/// flicker between B, K and M.
pub struct Network {
    interval: f64,
    iface: Option<String>,
    state: Mutex<NetState>,
}

type NetSample = (f64, HashMap<String, (f64, f64)>);

struct NetState {
    down: VecDeque<f64>,
    up: VecDeque<f64>,
    n: usize,
    last: Option<NetSample>,
}

fn is_physical_interface(name: &str) -> bool {
    name != "lo"
        && ![
            "docker",
            "veth",
            "br-",
            "virbr",
            "tailscale",
            "wg",
            "tun",
            "tap",
        ]
        .iter()
        .any(|p| name.starts_with(p))
}

impl Network {
    pub fn new(opts: Opts) -> Result<Network, String> {
        let n = match opts.get("smooth") {
            None => 2,
            Some(toml::Value::Integer(n)) if (1..=3600).contains(n) => *n,
            Some(_) => return Err("smooth must be an integer between 1 and 3600".into()),
        };
        Ok(Network {
            interval: interval(&opts, 1.0)?,
            iface: opts.str("interface").map(String::from),
            state: Mutex::new(NetState {
                down: VecDeque::new(),
                up: VecDeque::new(),
                n: n as usize,
                last: None,
            }),
        })
    }

    fn filter_counters(
        iface: Option<&str>,
        per: HashMap<String, (f64, f64)>,
    ) -> HashMap<String, (f64, f64)> {
        per.into_iter()
            .filter(|(name, _)| match iface {
                Some(i) => name == i,
                None => is_physical_interface(name),
            })
            .collect()
    }

    fn counters(&self) -> HashMap<String, (f64, f64)> {
        Self::filter_counters(self.iface.as_deref(), sys::net_counters())
    }

    fn record_counters(&self, now: f64, counters: HashMap<String, (f64, f64)>) {
        let mut s = self.state.lock().unwrap();
        if let Some((t0, previous)) = &s.last {
            let dt = (now - t0).max(1e-3);
            let (mut down, mut up) = (0.0, 0.0);
            for (name, (rx, tx)) in &counters {
                if let Some((rx0, tx0)) = previous.get(name) {
                    down += (rx - rx0).max(0.0);
                    up += (tx - tx0).max(0.0);
                }
            }
            let n = s.n;
            push(&mut s.down, n, down / dt);
            push(&mut s.up, n, up / dt);
        }
        s.last = Some((now, counters));
    }

    fn rate(samples: &VecDeque<f64>) -> String {
        let avg = if samples.is_empty() {
            0.0
        } else {
            samples.iter().sum::<f64>() / samples.len() as f64
        };
        human_bytes(avg, "/s", "K")
    }
}

fn push(q: &mut VecDeque<f64>, n: usize, v: f64) {
    if q.len() == n {
        q.pop_front();
    }
    q.push_back(v);
}

impl Widget for Network {
    fn kind(&self) -> &'static str {
        "network"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        self.record_counters(mono(), self.counters());
    }

    fn sample(&self) {
        let mut s = self.state.lock().unwrap();
        s.down = VecDeque::from(vec![1_800_000.0; s.n]);
        s.up = VecDeque::from(vec![420_000.0; s.n]);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        let y = d.card(w, h, Some("NET"));
        let s = self.state.lock().unwrap();
        let f = bold(30.0);
        let gap = (h as f64 - y - 2.0 * 36.0) / 3.0;
        let pad = d.t.pad as f64;
        let text = d.t.text;
        for (i, (arrow, color, samples)) in [("↓", d.t.cyan, &s.down), ("↑", d.t.magenta, &s.up)]
            .into_iter()
            .enumerate()
        {
            let ry = y + gap + i as f64 * (36.0 + gap) - 6.0;
            d.text(pad, ry, arrow, &f, color);
            d.text_right(w as f64 - pad, ry, &Self::rate(samples), &f, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::img::Image;

    fn opts(src: &str) -> Opts {
        Opts(toml::from_str(src).unwrap())
    }

    #[test]
    fn memory_styles_and_mem_numbers_toggle() {
        assert!(Memory::new(opts("color = \"bad\"")).is_err());
        assert!(Memory::new(opts("size = 0")).is_err());
        assert!(Memory::new(opts("size = \"bad\"")).is_err());
        assert!(Memory::new(opts("detail_size = 0")).is_err());

        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        for style in ["", "style = \"dense\"", "style = \"vertical\"", "style = \"card\"", "style = \"strip\""] {
            let m = Memory::new(opts(style)).unwrap();
            m.sample();
            let mut im = Image::rgb(200, 90, [0, 0, 0]);
            m.draw(&mut D::on(&mut im, false), 200, 90);
            assert!(im.data.iter().any(|&v| v > 0), "{style}");
        }

        let with_num = Memory::new(opts("mem_numbers = true")).unwrap();
        let no_num = Memory::new(opts("mem_numbers = false")).unwrap();
        with_num.sample();
        no_num.sample();
        let mut im_a = Image::rgb(200, 90, [0, 0, 0]);
        let mut im_b = Image::rgb(200, 90, [0, 0, 0]);
        with_num.draw(&mut D::on(&mut im_a, false), 200, 90);
        no_num.draw(&mut D::on(&mut im_b, false), 200, 90);
        assert!(im_a.diff_bbox(&im_b).is_some());
    }

    #[test]
    fn network_filters_virtual_interfaces_and_computes_smoothed_kbps() {
        assert!(Network::new(opts("smooth = 0")).is_err());
        assert!(Network::new(opts("smooth = 3601")).is_err());
        assert!(Network::new(opts("smooth = true")).is_err());
        assert!(Network::new(opts("smooth = \"fast\"")).is_err());
        let raw = HashMap::from([
            ("lo".into(), (1000.0, 1000.0)),
            ("docker0".into(), (1000.0, 1000.0)),
            ("veth1".into(), (1000.0, 1000.0)),
            ("br-1".into(), (1000.0, 1000.0)),
            ("tailscale0".into(), (1000.0, 1000.0)),
            ("wg0".into(), (1000.0, 1000.0)),
            ("tun0".into(), (1000.0, 1000.0)),
            ("enp5s0".into(), (500.0, 200.0)),
        ]);
        let filtered = Network::filter_counters(None, raw);
        assert_eq!(filtered.len(), 1);
        assert!(filtered.contains_key("enp5s0"));

        let net = Network::new(opts("smooth = 2")).unwrap();
        assert_eq!(Network::rate(&net.state.lock().unwrap().down), "0.0K/s");
        net.record_counters(10.0, HashMap::from([("enp5s0".into(), (0.0, 0.0))]));
        // 102_400 B over 1.0 s -> exact 100.0K/s on first delta (not halved by a 0.0 seed)
        net.record_counters(11.0, HashMap::from([("enp5s0".into(), (102_400.0, 0.0))]));
        assert_eq!(Network::rate(&net.state.lock().unwrap().down), "100.0K/s");
        // Counter reset clamps to 0 instead of negative
        net.record_counters(12.0, HashMap::from([("enp5s0".into(), (100.0, 0.0))]));
        assert_eq!(Network::rate(&net.state.lock().unwrap().down), "50.0K/s");

        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        net.sample();
        let mut im = Image::rgb(180, 90, [0, 0, 0]);
        net.draw(&mut D::on(&mut im, false), 180, 90);
        assert!(im.data.iter().any(|&v| v > 0));
    }
}
