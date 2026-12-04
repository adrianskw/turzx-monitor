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

impl Network {
    pub fn new(opts: Opts) -> Result<Network, String> {
        let n = opts.int("smooth", 2); // samples at 1 s each
        if n <= 0 {
            return Err("smooth must be a positive number of samples".into());
        }
        Ok(Network {
            interval: interval(&opts, 1.0)?,
            iface: opts.str("interface").map(String::from),
            state: Mutex::new(NetState {
                down: VecDeque::from([0.0]),
                up: VecDeque::from([0.0]),
                n: n as usize,
                last: None,
            }),
        })
    }

    fn counters(&self) -> HashMap<String, (f64, f64)> {
        let per = sys::net_counters();
        per.into_iter()
            .filter(|(name, _)| match &self.iface {
                Some(i) => name == i,
                None => {
                    name != "lo"
                        && !["docker", "veth", "br-"]
                            .iter()
                            .any(|p| name.starts_with(p))
                }
            })
            .collect()
    }

    fn rate(samples: &VecDeque<f64>) -> String {
        human_bytes(
            samples.iter().sum::<f64>() / samples.len() as f64,
            "/s",
            "K",
        )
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
        let (now, counters) = (mono(), self.counters());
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
