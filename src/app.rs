//! Main loop: schedule widget updates, redraw what changed, push dirty pixels.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::driver::{Display, HEIGHT, PreviewDisplay, TurzxDisplay, WIDTH};
use crate::img::Image;
use crate::session::{self, Mode};
use crate::theme::{self, D};
use crate::util::now;
use crate::widget::{Opts, Widget};
use crate::widgets::{self, weather::coordinates};
use crate::{log, sun};

pub const LAYOUTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/layouts");

pub static RUNNING: AtomicBool = AtomicBool::new(true);

type Box4 = (i32, i32, i32, i32);

pub struct Slot {
    pub widget: Arc<dyn Widget>,
    pub opts: Opts,
    pub bx: Box4,    // x, y, w, h
    pub frame: bool, // false: draw inside a shared [[card]] instead of its own
    next_due: f64,
    job: Option<JoinHandle<()>>,
    ready: bool,
    dirty: bool,
    last: Option<Image>,
    next_frame: f64,
}

fn parse_box(value: Option<&toml::Value>, label: &str) -> Result<Box4, String> {
    let err = || format!("{label}: box must be [x, y, width, height] with integers");
    let arr = value.and_then(|v| v.as_array()).ok_or_else(err)?;
    if arr.len() != 4 {
        return Err(err());
    }
    let mut n = [0i64; 4];
    for (i, v) in arr.iter().enumerate() {
        n[i] = v.as_integer().ok_or_else(err)?;
    }
    let [x, y, w, h] = n;
    if x < 0
        || y < 0
        || w <= 0
        || h <= 0
        || x.checked_add(w).is_none_or(|end| end > WIDTH as i64)
        || y.checked_add(h).is_none_or(|end| end > HEIGHT as i64)
    {
        return Err(format!(
            "{label}: box [{x}, {y}, {w}, {h}] must fit inside the {WIDTH}x{HEIGHT} display"
        ));
    }
    Ok((x as i32, y as i32, w as i32, h as i32))
}

fn overlap(a: Box4, b: Box4) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

fn contains(outer: Box4, inner: Box4) -> bool {
    outer.0 <= inner.0
        && outer.1 <= inner.1
        && inner.0 + inner.2 <= outer.0 + outer.2
        && inner.1 + inner.3 <= outer.1 + outer.3
}

/// Location from $TURZX_LATITUDE / $TURZX_LONGITUDE, so it can stay out of the layouts.
/// Empty unless set.
fn env_location() -> Result<toml::Table, String> {
    let mut values = toml::Table::new();
    for (name, env) in [
        ("latitude", "TURZX_LATITUDE"),
        ("longitude", "TURZX_LONGITUDE"),
    ] {
        if let Ok(v) = std::env::var(env) {
            values.insert(name.into(), toml::Value::String(v));
        }
    }
    if values.is_empty() {
        return Ok(values);
    }
    let (lat, lon) = coordinates(&Opts(values))
        .map_err(|e| format!("TURZX_LATITUDE / TURZX_LONGITUDE: {e}"))?
        .expect("both set");
    let mut out = toml::Table::new();
    out.insert("latitude".into(), toml::Value::Float(lat));
    out.insert("longitude".into(), toml::Value::Float(lon));
    Ok(out)
}

pub struct Config {
    pub display: toml::Table,
    pub slots: Vec<Slot>,
    pub cards: Vec<Box4>,
}

fn section_tables<'a>(cfg: &'a toml::Table, key: &str) -> Result<&'a [toml::Value], String> {
    match cfg.get(key) {
        None => Ok(&[]),
        Some(toml::Value::Array(items)) if items.iter().all(toml::Value::is_table) => Ok(items),
        Some(_) => Err(format!("{key} must be an array of tables ([[{key}]])")),
    }
}

fn display_table(cfg: &toml::Table) -> Result<Option<&toml::Table>, String> {
    match cfg.get("display") {
        None => Ok(None),
        Some(toml::Value::Table(table)) => Ok(Some(table)),
        Some(_) => Err("display must be a table ([display])".into()),
    }
}

fn validate_display(display: &toml::Table) -> Result<(), String> {
    for key in ["theme", "font", "port"] {
        if display.get(key).is_some_and(|value| !value.is_str()) {
            return Err(format!("display.{key} must be a string"));
        }
    }
    Ok(())
}

pub fn load_config(path: &Path, sample: bool) -> Result<Config, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cfg: toml::Table = text
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let home = env_location()?; // fills in where the layout gives no location
    let card_tables = section_tables(&cfg, "card")?;
    let widget_tables = section_tables(&cfg, "widget")?;
    let display_table = display_table(&cfg)?;
    if let Some(display) = display_table {
        validate_display(display)?;
    }
    let mut cards = Vec::new();
    for (i, c) in card_tables.iter().enumerate() {
        cards.push(parse_box(c.get("box"), &format!("card[{}]", i + 1))?);
    }
    for (i, card) in cards.iter().enumerate() {
        for (j, other) in cards[..i].iter().enumerate() {
            if overlap(*card, *other) {
                return Err(format!("card[{}] overlaps card[{}]", i + 1, j + 1));
            }
        }
    }
    // first pass: options, boxes and checks; widgets are made once partners are known
    let mut specs: Vec<(String, Opts, Box4, bool)> = Vec::new();
    for (i, spec) in widget_tables.iter().enumerate() {
        let mut spec = spec.as_table().expect("validated widget table").clone();
        let kind = spec.remove("type");
        let kind_s = kind.as_ref().and_then(|v| v.as_str()).map(String::from);
        if matches!(
            kind_s.as_deref(),
            Some("weather" | "clock_weather" | "forecast")
        ) {
            // time-only cards use it for sun times
            for (k, v) in &home {
                spec.entry(k.clone()).or_insert(v.clone());
            }
        }
        let label = format!(
            "widget[{}] ({})",
            i + 1,
            kind_s.as_deref().unwrap_or("missing type")
        );
        let bx = parse_box(spec.remove("box").as_ref(), &label)?;
        let frame = match spec.remove("frame") {
            None => true,
            Some(toml::Value::Boolean(b)) => b,
            Some(_) => return Err(format!("{label}: frame must be true or false")),
        };
        let kind = match kind_s {
            Some(k) if widgets::KINDS.contains(&k.as_str()) => k,
            other => {
                let shown = match &kind {
                    Some(toml::Value::String(_)) => format!("'{}'", other.unwrap_or_default()),
                    Some(v) => v.to_string(),
                    None => "None".into(),
                };
                let mut kinds = widgets::KINDS.to_vec();
                kinds.sort();
                return Err(format!(
                    "unknown widget type {shown}; available: {}",
                    kinds.join(", ")
                ));
            }
        };
        for (j, other) in specs.iter().enumerate() {
            if overlap(bx, other.2) {
                return Err(format!("{label} overlaps widget[{}] ({})", j + 1, other.0));
            }
        }
        if frame && cards.iter().any(|c| overlap(bx, *c)) {
            return Err(format!("{label}: framed widget overlaps a shared card"));
        }
        if !frame && !cards.iter().any(|c| contains(*c, bx)) {
            return Err(format!(
                "{label}: frame=false requires a containing [[card]]"
            ));
        }
        specs.push((kind, Opts(spec), bx, frame));
    }
    let mut slots: Vec<Slot> = Vec::new();
    for (i, (kind, opts, bx, frame)) in specs.iter().enumerate() {
        let label = format!("widget[{}] ({kind})", i + 1);
        // align = "time": a time-only clock_weather in the same row lends its digit size
        let partner = if kind == "clock_weather" && opts.is("align", "time") {
            specs
                .iter()
                .find(|(k, o, b, _)| {
                    k == "clock_weather" && o.is("show", "time") && (b.1, b.3) == (bx.1, bx.3)
                })
                .map(|(_, o, b, _)| (o.clone(), b.2, b.3))
        } else {
            None
        };
        let sources: Vec<(String, Arc<dyn Widget>)> = slots
            .iter()
            .filter(|s| matches!(s.widget.kind(), "cpu" | "gpu"))
            .map(|s| (s.widget.kind().to_string(), s.widget.clone()))
            .collect();
        let widget = widgets::make(kind, opts.clone(), partner, sources, sample)
            .map_err(|e| format!("{label}: {e}"))?;
        slots.push(Slot {
            widget,
            opts: opts.clone(),
            bx: *bx,
            frame: *frame,
            next_due: 0.0,
            job: None,
            ready: false,
            dirty: true,
            last: None,
            next_frame: 0.0,
        });
    }
    // agents' dense view shows the CPU/GPU graphs: hand it widgets made after it too
    let sources: Vec<(String, Arc<dyn Widget>)> = slots
        .iter()
        .filter(|s| matches!(s.widget.kind(), "cpu" | "gpu"))
        .map(|s| (s.widget.kind().to_string(), s.widget.clone()))
        .collect();
    for s in &slots {
        widgets::bind_history(&s.widget, &sources);
    }
    let mut display = home.clone();
    if let Some(d) = display_table {
        for (k, v) in d {
            display.insert(k.clone(), v.clone());
        }
    }
    Ok(Config {
        display,
        slots,
        cards,
    })
}

/// Screen background: gap color plus the shared cards that frameless widgets sit in.
fn background(cards: &[Box4]) -> Image {
    let t = theme::current();
    let mut img = Image::rgb(WIDTH, HEIGHT, t.bg);
    let mut d = D {
        im: &mut img,
        t,
        frameless: false,
    };
    for b in cards {
        d.card_rect(b.0 as f64, b.1 as f64, b.2 as f64, b.3 as f64);
    }
    img
}

fn render(slot: &Slot, bg: &Image) -> Image {
    let (x, y, w, h) = slot.bx;
    let t = theme::current();
    let mut img = if slot.frame {
        Image::rgb(w, h, t.bg)
    } else {
        bg.crop(x, y, x + w, y + h)
    };
    let mut d = D {
        im: &mut img,
        t,
        frameless: !slot.frame,
    };
    if !slot.ready {
        d.card(w, h, Some(&slot.widget.kind().to_uppercase()));
    } else {
        let widget = &slot.widget;
        let r =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| widget.draw(&mut d, w, h)));
        if r.is_err() {
            log::error(&format!("{}.draw failed", widget.kind()));
        }
    }
    img
}

fn spawn_update(widget: &Arc<dyn Widget>, once: bool) -> JoinHandle<()> {
    let w = widget.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if once { w.update_once() } else { w.update() }
        }));
        if r.is_err() {
            log::error(&format!("{}.update failed", w.kind()));
        }
    })
}

/// (latitude, longitude) from [display], else from the first widget that has them.
fn location(display: &toml::Table, slots: &[Slot]) -> Result<Option<(f64, f64)>, String> {
    let mut all = vec![Opts(display.clone())];
    all.extend(slots.iter().map(|s| s.opts.clone()));
    for opts in &all {
        if let Some(loc) = coordinates(opts).map_err(|e| format!("invalid location: {e}"))? {
            return Ok(Some(loc));
        }
    }
    Ok(None)
}

fn brightness_value(
    display: &toml::Table,
    key: &str,
    default: Option<i64>,
) -> Result<Option<i64>, String> {
    let err = || format!("{key} must be a number from 0 to 100");
    let value = match display.get(key) {
        None => return Ok(default),
        Some(toml::Value::Integer(i)) => *i,
        Some(toml::Value::Float(f)) if f.is_finite() && (0.0..=100.0).contains(f) => *f as i64,
        Some(toml::Value::String(s)) => s.trim().parse::<i64>().map_err(|_| err())?,
        Some(_) => return Err(err()),
    };
    if !(0..=100).contains(&value) {
        return Err(err());
    }
    Ok(Some(value))
}

fn truthy(t: &toml::Table, k: &str, default: bool) -> bool {
    Opts(t.clone()).truthy(k, default)
}

pub struct App {
    cfg: toml::Table,
    slots: Vec<Slot>,
    cards: Vec<Box4>,
    preview: Option<String>,
    display: Option<Box<dyn Display>>,
    bg: Image,
    canvas: Image,
    day_brightness: i64,
    brightness: i64,
    dim_brightness: i64,
    night_brightness: Option<i64>,
    location: Option<(f64, f64)>,
    next_sun_check: f64,
    follow_session: bool,
    theme_name: String,
    mode: Mode,
    mode_job: Option<mpsc::Receiver<Mode>>,
    next_session_check: f64,
    last_wall: Option<f64>,
    theme_mtime: Option<SystemTime>,
}

impl App {
    pub fn new(cfg: Config, preview: Option<String>) -> Result<App, String> {
        let display = cfg.display;
        if display.contains_key("animation") {
            return Err("animation is not supported by this build (the cubs animation stayed in the Python version)".into());
        }
        let brightness =
            brightness_value(&display, "brightness", Some(50))?.expect("brightness default");
        let night_brightness = brightness_value(&display, "night_brightness", None)?;
        let location = if night_brightness.is_some() {
            location(&display, &cfg.slots)?
        } else {
            None
        };
        if night_brightness.is_some() && location.is_none() {
            log::warning(
                "night_brightness needs latitude/longitude in [display] or a weather widget; ignoring it",
            );
        }
        let follow_session = truthy(&display, "follow_session", true) && preview.is_none();
        let theme_name = display
            .get("theme")
            .and_then(|v| v.as_str())
            .unwrap_or("current")
            .to_string();
        let mut app = App {
            dim_brightness: brightness_value(&display, "dim_brightness", Some(10))?
                .expect("dim brightness default"),
            cfg: display,
            slots: cfg.slots,
            cards: cfg.cards,
            preview,
            display: None,
            bg: Image::rgb(WIDTH, HEIGHT, [0, 0, 0]),
            canvas: Image::rgb(WIDTH, HEIGHT, [0, 0, 0]),
            day_brightness: brightness,
            brightness,
            night_brightness,
            location,
            next_sun_check: 0.0,
            follow_session,
            theme_name,
            mode: Mode::On,
            mode_job: None,
            next_session_check: 0.0,
            last_wall: None,
            theme_mtime: None,
        };
        app.update_sun(now());
        app.theme_mtime = app.theme_stamp();
        Ok(app)
    }

    /// A backward wall-clock correction must not defer updates for its duration.
    fn check_clock(&mut self, now: f64) {
        if let Some(last) = self.last_wall {
            if now < last - 1.0 {
                log::info("wall clock moved backward; rescheduling widgets");
                self.next_session_check = 0.0;
                self.next_sun_check = 0.0;
                for s in &mut self.slots {
                    s.next_due = 0.0;
                    s.next_frame = 0.0;
                }
            }
        }
        self.last_wall = Some(now);
    }

    fn connect(&mut self) -> io::Result<()> {
        let display: Box<dyn Display> = match &self.preview {
            Some(p) => Box::new(PreviewDisplay::new(p)),
            None => {
                let port = self
                    .cfg
                    .get("port")
                    .and_then(|v| v.as_str())
                    .unwrap_or("auto")
                    .to_string();
                let flip = truthy(&self.cfg, "flip", false);
                Box::new(TurzxDisplay::open(&port, self.brightness, flip)?)
            }
        };
        self.display = Some(display);
        self.mode = Mode::On;
        self.repaint()
    }

    /// Compose every widget into one full frame (no flash of blank cards).
    fn repaint(&mut self) -> io::Result<()> {
        self.bg = background(&self.cards);
        let mut base = self.bg.clone();
        for s in &mut self.slots {
            let img = render(s, &self.bg);
            s.dirty = false;
            base.paste(&img, s.bx.0, s.bx.1);
            s.last = Some(img);
        }
        self.canvas = base;
        self.display
            .as_mut()
            .expect("connected")
            .show_full(&self.canvas)
    }

    fn theme_stamp(&self) -> Option<SystemTime> {
        theme::theme_path(&self.theme_name)
            .ok()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
    }

    /// Every couple of seconds: follow lock/screensaver state and theme changes.
    fn watch_session(&mut self, now: f64) -> io::Result<()> {
        self.check_clock(now);
        if self.update_sun(now) && self.mode == Mode::On {
            if let Some(d) = self.display.as_mut() {
                log::info(&format!("brightness {} (sun)", self.brightness));
                d.set_brightness(self.brightness)?;
            }
        }
        if now < self.next_session_check {
            return Ok(());
        }
        if self.mode_job.is_none() {
            if self.follow_session {
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(session::mode());
                });
                self.mode_job = Some(rx);
            }
            let stamp = self.theme_stamp();
            if stamp != self.theme_mtime {
                log::info(&format!("theme changed; reloading {}", self.theme_name));
                match theme::load(&self.theme_name, None) {
                    Err(e) => log::warning(&format!(
                        "theme reload failed; retaining current colors: {e}"
                    )),
                    Ok(()) => {
                        self.theme_mtime = stamp;
                        if self.mode != Mode::Off {
                            self.repaint()?;
                        }
                    }
                }
            }
        }
        if let Some(rx) = &self.mode_job {
            match rx.try_recv() {
                Ok(new) => {
                    self.mode_job = None;
                    self.next_session_check = now + 2.0;
                    if new != self.mode {
                        self.apply_mode(new)?;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    log::error("session state check failed; retrying");
                    self.mode_job = None;
                    self.next_session_check = now + 2.0;
                }
            }
        } else {
            self.next_session_check = now + 2.0;
        }
        Ok(())
    }

    /// Recompute the day/night brightness once a minute; true if it changed.
    fn update_sun(&mut self, now: f64) -> bool {
        let (Some((lat, lon)), Some(night)) = (self.location, self.night_brightness) else {
            return false;
        };
        if now < self.next_sun_check {
            return false;
        }
        self.next_sun_check = now + 60.0;
        let level = sun::level(lat, lon, now, self.day_brightness, night);
        if level == self.brightness {
            return false;
        }
        self.brightness = level;
        true
    }

    fn apply_mode(&mut self, new: Mode) -> io::Result<()> {
        log::info(&format!("session {} -> {}", self.mode.name(), new.name()));
        let was_off = self.mode == Mode::Off;
        self.mode = new;
        let level = match new {
            Mode::On => self.brightness,
            Mode::Dim => self.dim_brightness,
            Mode::Off => 0,
        };
        self.display
            .as_mut()
            .expect("connected")
            .set_brightness(level)?;
        if was_off && new != Mode::Off {
            self.repaint()?; // frames were skipped while off
        }
        Ok(())
    }

    fn schedule(&mut self, now: f64) {
        self.check_clock(now);
        for s in &mut self.slots {
            if s.job.is_none() && now >= s.next_due {
                s.job = Some(spawn_update(&s.widget, false));
            }
            if s.job.as_ref().is_some_and(|j| j.is_finished()) {
                let _ = s.job.take().map(|j| j.join());
                s.ready = true;
                s.dirty = true;
                // align to wall clock so e.g. the clock ticks right on the second
                let mut iv = s.widget.next_delay();
                if !iv.is_finite() || iv <= 0.0 {
                    log::error(&format!(
                        "{}.next_delay() returned {iv}; using interval {}",
                        s.widget.kind(),
                        s.widget.interval()
                    ));
                    iv = s.widget.interval();
                }
                s.next_due = ((now / iv).floor() + 1.0) * iv;
                s.next_frame = 0.0; // new data may need a faster animation cadence
            }
            if s.widget.frame_interval().is_some() && s.ready && now >= s.next_frame {
                // animation: redraw, don't re-fetch
                s.dirty = true;
                s.next_frame = s.widget.next_frame(now);
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let display = self.display.as_mut().expect("connected");
        for s in &mut self.slots {
            if !s.dirty {
                continue;
            }
            s.dirty = false;
            let (x, y, _, _) = s.bx;
            let img = render(s, &self.bg);
            let bbox = match &s.last {
                None => Some((0, 0, img.w, img.h)),
                Some(last) => img.diff_bbox(last),
            };
            if let Some((x0, y0, x1, y1)) = bbox {
                let region = img.crop(x0, y0, x1, y1);
                self.canvas.paste(&region, x + x0, y + y0);
                s.last = Some(img);
                display.show_region(&region, x + x0, y + y0)?;
            } else {
                s.last = Some(img);
            }
        }
        if display.needs_full() {
            display.show_full(&self.canvas)?;
        }
        Ok(())
    }

    pub fn run(&mut self, once: bool, sample: bool) -> Result<(), String> {
        if let Err(e) = self.connect() {
            if self.preview.is_some() {
                return Err(e.to_string()); // a PNG path error cannot be fixed by reconnecting
            }
            log::error(&format!("display init failed; retrying: {e}"));
            self.reconnect();
        }
        if !RUNNING.load(Ordering::SeqCst) {
            return Ok(());
        }
        if sample {
            for s in &mut self.slots {
                s.widget.sample();
                s.ready = true;
                s.dirty = true;
            }
            return self.flush().map_err(|e| e.to_string());
        }
        if once {
            let jobs: Vec<JoinHandle<()>> = self
                .slots
                .iter()
                .map(|s| spawn_update(&s.widget, true))
                .collect();
            let deadline = Instant::now() + Duration::from_secs(60);
            while jobs.iter().any(|j| !j.is_finished()) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let pending = jobs.iter().filter(|j| !j.is_finished()).count();
            if pending > 0 {
                log::warning(&format!(
                    "{pending} widget update(s) did not finish within 60 seconds"
                ));
            }
            for (s, j) in self.slots.iter_mut().zip(&jobs) {
                if j.is_finished() {
                    s.ready = true;
                    s.dirty = true;
                }
            }
            return self.flush().map_err(|e| e.to_string());
        }
        while RUNNING.load(Ordering::SeqCst) {
            let now = now();
            let step = (|| -> io::Result<()> {
                self.watch_session(now)?;
                if self.mode != Mode::Off {
                    self.schedule(now);
                    self.flush()?;
                }
                Ok(())
            })();
            if let Err(e) = step {
                // serial link dropped (unplug, screen reset, suspend)
                if self.preview.is_some() {
                    return Err(e.to_string());
                }
                log::error(&format!("display I/O error; reconnecting: {e}"));
                self.reconnect();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn reconnect(&mut self) {
        self.display = None;
        while RUNNING.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(3));
            if !RUNNING.load(Ordering::SeqCst) {
                break;
            }
            match self.connect() {
                Ok(()) => return,
                Err(e) => {
                    log::warning(&format!("reconnect failed: {e}"));
                    self.display = None;
                }
            }
        }
    }

    /// On exit: don't leave a frozen dashboard lit (unless it was a one-shot render).
    pub fn close(&mut self, once: bool) {
        if let Some(d) = self.display.as_mut() {
            if !once {
                let _ = d.set_brightness(0);
            }
        }
        self.display = None;
    }
}

pub fn layout_path(layout: &str, config: Option<&str>) -> PathBuf {
    match config {
        Some(c) => PathBuf::from(c),
        None => Path::new(LAYOUTS).join(format!("{layout}.toml")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_bounds_reject_overflow_and_outside_edges() {
        let value = |x, y, w, h| {
            toml::Value::Array([x, y, w, h].into_iter().map(toml::Value::Integer).collect())
        };
        assert_eq!(
            parse_box(Some(&value(0, 0, 800, 480)), "widget").unwrap(),
            (0, 0, 800, 480)
        );
        assert!(parse_box(Some(&value(i64::MAX, 0, 1, 1)), "widget").is_err());
        assert!(parse_box(Some(&value(0, i64::MAX, 1, 1)), "widget").is_err());
        assert!(parse_box(Some(&value(799, 0, 2, 1)), "widget").is_err());
    }

    #[test]
    fn malformed_layout_sections_are_rejected() {
        let cfg: toml::Table = "widget = 'clock'\ncard = [1]\ndisplay = 42"
            .parse()
            .unwrap();
        assert!(section_tables(&cfg, "widget").is_err());
        assert!(section_tables(&cfg, "card").is_err());
        assert!(display_table(&cfg).is_err());
        let empty = toml::Table::new();
        assert!(section_tables(&empty, "widget").unwrap().is_empty());
        assert!(display_table(&empty).unwrap().is_none());
        let mut bad_display = toml::Table::new();
        bad_display.insert("port".into(), toml::Value::Integer(42));
        assert!(validate_display(&bad_display).is_err());
    }

    #[test]
    fn brightness_rejects_values_that_could_darken_or_overdrive_the_panel() {
        let mut cfg = toml::Table::new();
        assert_eq!(
            brightness_value(&cfg, "brightness", Some(50)).unwrap(),
            Some(50)
        );
        for value in [
            toml::Value::Float(f64::NAN),
            toml::Value::Float(f64::INFINITY),
            toml::Value::Integer(-1),
            toml::Value::Integer(101),
            toml::Value::String("wrong".into()),
            toml::Value::Boolean(true),
        ] {
            cfg.insert("brightness".into(), value);
            assert!(brightness_value(&cfg, "brightness", Some(50)).is_err());
        }
    }
}
