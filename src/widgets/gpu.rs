//! NVIDIA GPU via NVML (libnvidia-ml, loaded at run time so the build needs no driver).

use std::any::Any;
use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::sync::{Mutex, OnceLock};

use crate::theme::{
    self, D, Rolling, bold, headline_y, human_bytes, pct_text, regular, temp_text, watts_text,
};
use crate::util::mono;
use crate::widget::{Opts, Widget, interval, smooth};

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default)]
struct MemoryInfo {
    total: u64,
    free: u64,
    used: u64,
}

struct Nvml {
    init: unsafe extern "C" fn() -> c_int,
    handle_by_index: unsafe extern "C" fn(c_uint, *mut Handle) -> c_int,
    utilization: unsafe extern "C" fn(Handle, *mut Utilization) -> c_int,
    temperature: unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int,
    memory: unsafe extern "C" fn(Handle, *mut MemoryInfo) -> c_int,
    power: unsafe extern "C" fn(Handle, *mut c_uint) -> c_int,
}

fn nvml() -> Option<&'static Nvml> {
    static LIB: OnceLock<Option<Nvml>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        let lib = libc::dlopen(c"libnvidia-ml.so.1".as_ptr(), libc::RTLD_NOW);
        if lib.is_null() {
            return None;
        }
        let sym = |name: &CStr| {
            let p = libc::dlsym(lib, name.as_ptr() as *const c_char);
            (!p.is_null()).then_some(p)
        };
        let loaded = (|| {
            Some(Nvml {
                init: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> c_int>(sym(
                    c"nvmlInit_v2",
                )?),
                handle_by_index: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(c_uint, *mut Handle) -> c_int,
                >(sym(c"nvmlDeviceGetHandleByIndex_v2")?),
                utilization: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Handle, *mut Utilization) -> c_int,
                >(sym(c"nvmlDeviceGetUtilizationRates")?),
                temperature: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int,
                >(sym(c"nvmlDeviceGetTemperature")?),
                memory: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Handle, *mut MemoryInfo) -> c_int,
                >(sym(c"nvmlDeviceGetMemoryInfo")?),
                power: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Handle, *mut c_uint) -> c_int,
                >(sym(c"nvmlDeviceGetPowerUsage")?),
            })
        })();
        if loaded.is_none() {
            libc::dlclose(lib);
        }
        loaded
    })
    .as_ref()
}

fn nvml_init(lib: &Nvml) -> bool {
    static READY: Mutex<bool> = Mutex::new(false);
    let mut ready = READY.lock().unwrap_or_else(|e| e.into_inner());
    if !*ready && unsafe { (lib.init)() } == 0 {
        *ready = true;
    }
    *ready
}

const RETRY_DELAY: f64 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Device {
    None,
    Live(usize),
    Sample,
}

struct State {
    history: VecDeque<f64>,
    device: Device,
    next_init: f64,
    util: f64,
    temp: f64,
    power: Option<f64>,
    mem_used: f64,
    mem_total: f64,
    avg_util: Rolling,
    avg_temp: Rolling,
    avg_power: Rolling,
    graph_avg: Rolling,
}

pub struct Gpu {
    opts: Opts,
    interval: f64,
    index: u32,
    state: Mutex<State>,
}

impl Gpu {
    pub fn new(opts: Opts, sample: bool) -> Result<Gpu, String> {
        let index_raw = opts.int("index", 0);
        if index_raw < 0 {
            return Err("index must be a nonnegative integer".into());
        }
        let index = u32::try_from(index_raw).map_err(|_| "index is too large".to_string())?;
        crate::theme::current().role(opts.str_or("color", "magenta"))?;
        let interval = interval(&opts, 1.0)?;
        let n = smooth(&opts, "smooth", interval, 2.0)?; // rolling means for the displayed numbers
        let g = smooth(&opts, "graph_smooth", interval, 2.0)
            .map_err(|_| "graph_smooth must be a finite number >= 0 seconds".to_string())?;
        let gpu = Gpu {
            opts,
            interval,
            index,
            state: Mutex::new(State {
                history: VecDeque::from(vec![0.0; 60]),
                device: Device::None,
                next_init: 0.0,
                util: 0.0,
                temp: 0.0,
                power: None,
                mem_used: 0.0,
                mem_total: 0.0,
                avg_util: Rolling::new(n),
                avg_temp: Rolling::new(n),
                avg_power: Rolling::new(n),
                graph_avg: Rolling::new(g),
            }),
        };
        if !sample {
            gpu.connect();
        }
        Ok(gpu)
    }

    fn connect(&self) {
        let Some(lib) = nvml() else { return };
        {
            let s = self.state.lock().unwrap();
            if s.device != Device::None || mono() < s.next_init {
                return;
            }
        }
        if !nvml_init(lib) {
            let mut s = self.state.lock().unwrap();
            s.device = Device::None;
            s.next_init = mono() + RETRY_DELAY;
            return;
        }
        let mut h: Handle = std::ptr::null_mut();
        let ok = unsafe { (lib.handle_by_index)(self.index, &mut h) } == 0 && !h.is_null();
        let mut s = self.state.lock().unwrap();
        if ok {
            s.device = Device::Live(h as usize);
        } else {
            s.device = Device::None;
            s.next_init = mono() + RETRY_DELAY;
        }
    }

    fn draw_dense(&self, d: &mut D, w: f64, h: f64, s: &State) {
        let o = &self.opts;
        let pad = d.t.pad as f64;
        let muted = d.t.muted;
        d.text(
            pad,
            7.0,
            o.str_or("label", "\u{F0FB2}"),
            &regular(28.0),
            muted,
        );
        if s.device == Device::None {
            d.text_right(w - pad, 8.0, "n/a", &bold(27.0), muted);
            return;
        }
        let color = d.role(o.str_or("color", "magenta"));
        let mut fields = vec![
            (format!("{}%", theme::f0(s.util)), color),
            (
                format!("{}{}", theme::f0(s.temp), o.str_or("temp_unit", "°")),
                d.t.threshold_color(
                    Some(s.temp),
                    o.num("temp_warn", 75.0),
                    o.num("temp_crit", 83.0),
                ),
            ),
        ];
        if let (true, Some(p)) = (o.truthy("power", true), s.power) {
            fields.push((
                format!("{}W", theme::f0(p)),
                d.t.threshold_color(
                    s.power,
                    o.num("power_warn", 180.0),
                    o.num("power_crit", 210.0),
                ),
            ));
        }
        d.fields_right(w - pad, 8.0, &fields, &bold(27.0), " ");
        let vram = if s.mem_total != 0.0 {
            100.0 * s.mem_used / s.mem_total
        } else {
            0.0
        };
        let label = format!(
            "{}/{}",
            human_bytes(s.mem_used, "", "B"),
            human_bytes(s.mem_total, "", "B")
        );
        let f = bold(12.0);
        let bar_w = (w - 2.0 * pad - f.length(&label) - 10.0).max(1.0);
        let history: Vec<f64> = s.history.iter().copied().collect();
        d.sparkline(
            pad,
            h - 34.0,
            bar_w,
            9.0,
            &history,
            100.0,
            Some(color),
            true,
        );
        d.text_right(w - pad, h - 32.0, &label, &f, muted);
        d.bar(pad, h - 14.0, bar_w, 7.0, vram, Some(color), 1.0);
    }
}

impl Widget for Gpu {
    fn kind(&self) -> &'static str {
        "gpu"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        self.connect();
        let handle = {
            let s = self.state.lock().unwrap();
            match s.device {
                Device::Live(h) => h,
                _ => return,
            }
        };
        let Some(lib) = nvml() else { return };
        let h = handle as Handle;
        let (mut util, mut temp, mut mem) =
            (Utilization::default(), 0 as c_uint, MemoryInfo::default());
        let failed = unsafe {
            (lib.utilization)(h, &mut util) != 0
                || (lib.temperature)(h, 0, &mut temp) != 0
                || (lib.memory)(h, &mut mem) != 0
        };
        if failed {
            let mut s = self.state.lock().unwrap();
            if s.device == Device::Live(handle) {
                s.device = Device::None;
                s.next_init = mono() + RETRY_DELAY;
            }
            return;
        }
        let power_w = if self.opts.truthy("power", true) {
            let mut mw: c_uint = 0;
            (unsafe { (lib.power)(h, &mut mw) } == 0).then_some(mw as f64 / 1000.0)
        } else {
            None
        };
        let mut s = self.state.lock().unwrap();
        if s.device != Device::Live(handle) {
            return;
        }
        let g = s.graph_avg.add(util.gpu as f64); // graph: rolling mean over `graph_smooth` s
        s.history.pop_front();
        s.history.push_back(g);
        s.util = s.avg_util.add(util.gpu as f64);
        s.temp = s.avg_temp.add(temp as f64);
        s.power = power_w.map(|w| s.avg_power.add(w));
        (s.mem_used, s.mem_total) = (mem.used as f64, mem.total as f64);
    }

    fn sample(&self) {
        let mut s = self.state.lock().unwrap();
        s.device = Device::Sample;
        (s.util, s.temp, s.power) = (64.0, 61.0, Some(142.0));
        (s.mem_used, s.mem_total) = (8.0 * crate::sample::GIB, 12.0 * crate::sample::GIB);
        s.history = (0..60)
            .map(|i| 44.0 + 18.0 * (i as f64 / 6.0).sin() + i as f64 / 5.0)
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
        let (wf, hf) = (w as f64, h as f64);
        if o.is("style", "dense") {
            self.draw_dense(d, wf, hf, &s);
            return;
        }
        let size = o.num("size", 30.0);
        let label = o.str_or("label", "GPU");
        if s.device == Device::None {
            let muted = d.t.muted;
            d.stat_line(wf, 6.0, label, &[("n/a".into(), muted)], 30.0, " ");
            return;
        }
        let color = d.role(o.str_or("color", "magenta"));
        let pad = d.t.pad as f64;
        let history: Vec<f64> = s.history.iter().copied().collect();
        // vram = "inline": a VRAM bar in the headline, between the icon and the readings,
        // with the graph under the headline instead of behind it
        let inline = o.is("vram", "inline");
        if !inline {
            d.sparkline(
                pad,
                6.0,
                wf - 2.0 * pad,
                hf - 36.0,
                &history,
                100.0,
                Some(color),
                true,
            );
        }
        let mut fields = vec![
            (pct_text(s.util), color),
            (
                temp_text(s.temp, o.str_or("temp_unit", "°C")),
                d.t.threshold_color(
                    Some(s.temp),
                    o.num("temp_warn", 75.0),
                    o.num("temp_crit", 83.0),
                ),
            ),
        ];
        if let (true, Some(p)) = (o.truthy("power", true), s.power) {
            fields.push((
                watts_text(p, 3),
                d.t.threshold_color(
                    s.power,
                    o.num("power_warn", 180.0),
                    o.num("power_crit", 210.0),
                ),
            ));
        }
        let vram = if s.mem_total != 0.0 {
            100.0 * s.mem_used / s.mem_total
        } else {
            0.0
        };
        let y = if inline { headline_y(&d.t, size) } else { 6.0 };
        d.stat_line(wf, y, label, &fields, size, " ");
        if inline {
            d.graph_with_bar(wf, hf, size, &history, color, vram, color, &fields, y, " ");
            return;
        }
        d.usage_bar(
            wf,
            hf,
            vram,
            s.mem_used,
            s.mem_total,
            color,
            o.truthy("mem_numbers", true),
        );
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
    fn gpu_option_validation_and_unavailable_state_render_cleanly() {
        for bad in ["index = -1", "color = \"bogus\"", "graph_smooth = -1"] {
            assert!(Gpu::new(opts(bad), true).is_err(), "{bad}");
        }
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        let g = Gpu::new(opts(""), true).unwrap();
        let mut im = Image::rgb(300, 90, [0, 0, 0]);
        g.draw(&mut D::on(&mut im, false), 300, 90);
        let mut dense = Image::rgb(260, 72, [0, 0, 0]);
        let gd = Gpu::new(opts("style = \"dense\""), true).unwrap();
        gd.draw(&mut D::on(&mut dense, false), 260, 72);
        assert!(im.data.iter().any(|&v| v > 0));
    }

    #[test]
    fn gpu_sample_renders_regular_inline_and_dense_modes() {
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        for cfg in ["", "vram = \"inline\"", "style = \"dense\""] {
            let g = Gpu::new(opts(cfg), true).unwrap();
            g.sample();
            assert_eq!(g.history().map(|h| h.len()), Some(60));
            let mut im = Image::rgb(332, 90, [0, 0, 0]);
            g.draw(&mut D::on(&mut im, false), 332, 90);
            assert!(im.data.iter().any(|&v| v > 0));
        }
    }
}
