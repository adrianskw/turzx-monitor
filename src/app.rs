//! Main loop: schedule widget updates on a fixed worker pool, redraw what changed using
//! reusable image buffers, and push dirty pixels.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use crate::companion::{self, Companion};
use crate::driver::{self, Display, HEIGHT, PreviewDisplay, TurzxDisplay, WIDTH};
use crate::img::Image;
use crate::session::{self, Mode};
use crate::theme::{self, D};
use crate::util::now;
use crate::widget::{Opts, Widget};
use crate::widgets::{self, weather::coordinates};
use crate::{log, sun, sys};

/// How often the main loop reports (and trims) its memory.
const MEMORY_CHECK_SECONDS: f64 = 3600.0;
/// Heap that survives a trim past this is a leak: exit between frames and let systemd
/// restart us (normal is ~35 MB).
const MEMORY_LIMIT_KB: u64 = 400 * 1024;
/// Persistent background worker threads (bounded count keeps glibc allocator arenas bounded).
const WORKER_THREADS: usize = 4;
/// Upper bound on main-loop sleep so SIGINT/SIGTERM is noticed promptly.
const MAX_IDLE_WAIT: Duration = Duration::from_millis(250);
const DISPLAY_RETRY: Duration = Duration::from_secs(3);
const REPLUG_HINT_AFTER: Duration = Duration::from_secs(120);

pub const LAYOUTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/layouts");

pub static RUNNING: AtomicBool = AtomicBool::new(true);

type Box4 = (i32, i32, i32, i32);

enum Event {
    SlotDone { generation: u64, idx: usize },
    Session(Mode),
    DisplayOpened {
        level: i64,
        result: io::Result<TurzxDisplay>,
    },
}

type Job = Box<dyn FnOnce() + Send + 'static>;

struct PoolState {
    queue: VecDeque<Job>,
    closed: bool,
}

/// How long dropping the pool waits for running jobs before letting them go.
const POOL_DRAIN: Duration = Duration::from_secs(2);

/// Fixed-size worker pool so widget updates and session checks never churn OS threads.
struct WorkerPool {
    state: Arc<(Mutex<PoolState>, Condvar)>,
    handles: Vec<std::thread::JoinHandle<()>>,
}

impl WorkerPool {
    fn new(threads: usize) -> WorkerPool {
        let state = Arc::new((
            Mutex::new(PoolState {
                queue: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let mut handles = Vec::with_capacity(threads);
        for i in 0..threads {
            let shared = state.clone();
            if let Ok(handle) = std::thread::Builder::new()
                .name(format!("turzx-worker-{i}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let (lock, cv) = &*shared;
                            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                            while g.queue.is_empty() && !g.closed {
                                g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                            }
                            if g.closed && g.queue.is_empty() {
                                return;
                            }
                            g.queue.pop_front()
                        };
                        if let Some(job) = job {
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                        }
                    }
                })
            {
                handles.push(handle);
            }
        }
        WorkerPool { state, handles }
    }

    fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        let (lock, cv) = &*self.state;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !g.closed {
            g.queue.push_back(Box::new(job));
            cv.notify_one();
        }
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        let (lock, cv) = &*self.state;
        {
            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
            g.closed = true;
            g.queue.clear();
            cv.notify_all();
        }
        // Subprocess helpers stop on shutdown, but a weather fetch can't be interrupted and
        // the exit shouldn't wait out its 15 s timeout: give jobs a moment, then let go of
        // any still running (the process is ending).
        let deadline = Instant::now() + POOL_DRAIN;
        while self.handles.iter().any(|h| !h.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        for handle in self.handles.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }
}

pub struct Slot {
    pub widget: Arc<dyn Widget>,
    pub opts: Opts,
    pub bx: Box4,    // x, y, w, h
    pub frame: bool, // false: draw inside a shared [[card]] instead of its own
    next_due: f64,
    in_flight: bool,
    ready: bool,
    dirty: bool,
    scratch: Image,      // reusable render target, swapped with `last` each draw
    last: Option<Image>, // previous rendered frame for diffing
    next_frame: f64,
}

impl Slot {
    fn new(widget: Arc<dyn Widget>, opts: Opts, bx: Box4, frame: bool) -> Self {
        Self {
            widget,
            opts,
            bx,
            frame,
            next_due: 0.0,
            in_flight: false,
            ready: false,
            dirty: true,
            scratch: Image::rgb(bx.2, bx.3, [0, 0, 0]),
            last: None,
            next_frame: 0.0,
        }
    }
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

pub fn font_scale(value: Option<&toml::Value>) -> Result<Option<f64>, String> {
    let err =
        || "font_scale must be \"match\" or a finite number above 0 and at most 4".to_string();
    let scale = match value {
        None => return Ok(None),
        Some(toml::Value::String(s)) if s == "match" => return Ok(None),
        Some(toml::Value::Integer(n)) => *n as f64,
        Some(toml::Value::Float(n)) => *n,
        Some(toml::Value::String(s)) => s.trim().parse::<f64>().map_err(|_| err())?,
        Some(_) => return Err(err()),
    };
    if !scale.is_finite() || scale <= 0.0 || scale > 4.0 {
        return Err(err());
    }
    Ok(Some(scale))
}

pub fn margin(value: Option<&toml::Value>) -> Result<Option<i32>, String> {
    match value {
        None => Ok(None),
        Some(toml::Value::Integer(n)) if (0..=40).contains(n) => Ok(Some(*n as i32)),
        Some(_) => Err("margin must be a whole number of pixels from 0 to 40".into()),
    }
}

/// Validate and apply `[display]` theme, font, font_scale and margin settings.
pub fn apply_display_theme(display: &toml::Table) -> Result<(), String> {
    let get_str = |k: &str| display.get(k).and_then(|v| v.as_str()).map(String::from);
    let num = |k: &str| match display.get(k) {
        Some(toml::Value::Integer(i)) => Some(*i as f64),
        Some(toml::Value::Float(f)) => Some(*f),
        _ => None,
    };
    let lift = match display.get("muted_lift") {
        None => Some(0.0),
        Some(_) => Some(num("muted_lift").ok_or("muted_lift must be a number from 0 to 1")?),
    };
    if let Some(l) = lift
        && (!l.is_finite() || !(0.0..=1.0).contains(&l))
    {
        return Err("muted_lift must be from 0 to 1".into());
    }
    let scale = font_scale(display.get("font_scale"))?;
    let m = margin(display.get("margin"))?;
    theme::use_font(get_str("font").as_deref(), scale)?;
    theme::load(&get_str("theme").unwrap_or_else(|| "current".into()), lift)?;
    theme::set_margin(m);
    Ok(())
}

pub fn load_config(path: &Path, sample: bool) -> Result<Config, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    load_config_str(&text, sample).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn load_config_str(text: &str, sample: bool) -> Result<Config, String> {
    let cfg: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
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
        let widget = widgets::make(kind, opts.clone(), partner, sample)
            .map_err(|e| format!("{label}: {e}"))?;
        slots.push(Slot::new(widget, opts.clone(), *bx, *frame));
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
fn background_into(bg: &mut Image, cards: &[Box4]) {
    let t = theme::current();
    bg.fill_rgb(WIDTH, HEIGHT, t.bg);
    let mut d = D {
        im: bg,
        t,
        frameless: false,
    };
    for b in cards {
        d.card_rect(b.0 as f64, b.1 as f64, b.2 as f64, b.3 as f64);
    }
}

/// Render a slot into its reusable `scratch` buffer without allocating a new Image.
fn render_into_scratch(slot: &mut Slot, bg: &Image) {
    let (x, y, w, h) = slot.bx;
    let t = theme::current();
    if slot.frame {
        slot.scratch.fill_rgb(w, h, t.bg);
    } else {
        bg.crop_into(&mut slot.scratch, x, y, x + w, y + h);
    }
    let mut d = D {
        im: &mut slot.scratch,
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

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

pub struct App {
    cfg: toml::Table,
    slots: Vec<Slot>,
    visible_slots: usize,
    companion: Option<Companion>,
    cards: Vec<Box4>,
    layout_file: Option<PathBuf>,
    layout_mtime: Option<SystemTime>,
    preview: Option<String>,
    display: Option<Box<dyn Display>>,
    opening_display: bool,
    next_display_retry: Option<Instant>,
    /// When the display stopped answering, and whether the replug hint has been logged.
    display_down_since: Option<Instant>,
    replug_hinted: bool,
    bg: Image,
    canvas: Image,
    crop_buf: Image,
    day_brightness: i64,
    brightness: i64,
    dim_brightness: i64,
    night_brightness: Option<i64>,
    location: Option<(f64, f64)>,
    next_sun_check: f64,
    follow_session: bool,
    theme_name: String,
    mode: Mode,
    session_in_flight: bool,
    next_session_check: f64,
    last_wall: Option<f64>,
    theme_mtime: Option<SystemTime>,
    next_memory_check: f64,
    generation: u64,
    pool: WorkerPool,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
}

impl App {
    pub fn new(
        cfg: Config,
        layout_file: Option<PathBuf>,
        preview: Option<String>,
    ) -> Result<App, String> {
        let display = cfg.display;
        if display.contains_key("animation") {
            return Err("animation is not supported by this build".into());
        }
        let brightness =
            brightness_value(&display, "brightness", Some(50))?.expect("brightness default");
        let dim_brightness =
            brightness_value(&display, "dim_brightness", Some(10))?.expect("dim brightness default");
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
        let layout_mtime = layout_file.as_deref().and_then(file_mtime);
        let (tx, rx) = mpsc::channel();
        let mut app = App {
            dim_brightness,
            cfg: display,
            visible_slots: cfg.slots.len(),
            slots: cfg.slots,
            companion: None,
            cards: cfg.cards,
            layout_file,
            layout_mtime,
            preview,
            display: None,
            opening_display: false,
            next_display_retry: None,
            display_down_since: None,
            replug_hinted: false,
            bg: Image::rgb(WIDTH, HEIGHT, [0, 0, 0]),
            canvas: Image::rgb(WIDTH, HEIGHT, [0, 0, 0]),
            crop_buf: Image::rgb(0, 0, [0, 0, 0]),
            day_brightness: brightness,
            brightness,
            night_brightness,
            location,
            next_sun_check: 0.0,
            follow_session,
            theme_name,
            mode: Mode::On,
            session_in_flight: false,
            next_session_check: 0.0,
            last_wall: None,
            theme_mtime: None,
            next_memory_check: now() + MEMORY_CHECK_SECONDS,
            generation: 0,
            pool: WorkerPool::new(WORKER_THREADS),
            tx,
            rx,
        };
        app.update_sun(now());
        app.theme_mtime = app.theme_stamp();
        Ok(app)
    }

    pub(crate) fn enable_companion(&mut self, dir: &Path) -> Result<(), String> {
        self.companion = Some(Companion::start(dir)?);
        self.sync_companion_widgets();
        if let Some(c) = &self.companion {
            c.set_away(!self.follow_session || self.mode != Mode::On);
        }
        Ok(())
    }

    fn sync_companion_widgets(&mut self) {
        let Some(companion) = &self.companion else {
            return;
        };
        let visible = &self.slots[..self.visible_slots];
        for widget in companion::missing_widgets(visible.iter().map(|slot| &slot.widget)) {
            self.slots
                .push(Slot::new(widget, Opts::default(), (0, 0, 0, 0), false));
        }
        companion.set_widgets(self.slots.iter().map(|slot| &slot.widget));
    }

    /// A backward wall-clock correction must not defer updates for its duration.
    fn check_clock(&mut self, now: f64) {
        if let Some(last) = self.last_wall
            && now < last - 1.0
        {
            log::info("wall clock moved backward; rescheduling widgets");
            self.next_session_check = 0.0;
            self.next_sun_check = 0.0;
            self.next_memory_check = 0.0;
            for s in &mut self.slots {
                s.next_due = 0.0;
                s.next_frame = 0.0;
            }
        }
        self.last_wall = Some(now);
    }

    fn display_options(&self) -> (String, bool) {
        let port = self
            .cfg
            .get("port")
            .and_then(|value| value.as_str())
            .unwrap_or("auto");
        (port.to_owned(), truthy(&self.cfg, "flip", false))
    }

    fn brightness_for(&self, mode: Mode) -> i64 {
        match mode {
            Mode::On => self.brightness,
            Mode::Dim => self.dim_brightness,
            Mode::Off => 0,
        }
    }

    fn screen_visible(&self) -> bool {
        self.display.is_some() && self.mode != Mode::Off
    }

    fn connect(&mut self) -> io::Result<()> {
        let display: Box<dyn Display> = match &self.preview {
            Some(p) => Box::new(PreviewDisplay::new(p)),
            None => {
                let (port, flip) = self.display_options();
                Box::new(TurzxDisplay::open(
                    &port,
                    self.brightness_for(self.mode),
                    flip,
                )?)
            }
        };
        self.display = Some(display);
        self.repaint()
    }

    fn open_display_when_due(&mut self) {
        if self.display.is_some()
            || self.opening_display
            || self.next_display_retry.is_some_and(|retry| Instant::now() < retry)
        {
            return;
        }
        self.opening_display = true;
        let (port, flip) = self.display_options();
        let level = self.brightness_for(self.mode);
        let tx = self.tx.clone();
        self.pool.spawn(move || {
            // USB discovery and the firmware handshake can take several seconds.
            let result = TurzxDisplay::open(&port, level, flip);
            let _ = tx.send(Event::DisplayOpened { level, result });
        });
    }

    fn display_failed(&mut self, error: io::Error) -> Result<(), String> {
        if self.preview.is_some() {
            return Err(error.to_string());
        }
        if self.next_display_retry.is_none() {
            log::warning(&format!("display unavailable, retrying: {error}"));
        }
        let down = *self.display_down_since.get_or_insert_with(Instant::now);
        // A present screen that stops answering doesn't recover by itself (docs/DESIGN.md).
        if !self.replug_hinted
            && down.elapsed() >= REPLUG_HINT_AFTER
            && driver::display_present()
        {
            log::error(&format!(
                "display present but not answering for {} min ({error}); unplug and replug it",
                REPLUG_HINT_AFTER.as_secs() / 60
            ));
            self.replug_hinted = true;
        }
        self.display = None;
        self.next_display_retry = Some(Instant::now() + DISPLAY_RETRY);
        Ok(())
    }

    /// Compose every widget into one full frame (no flash of blank cards).
    fn repaint(&mut self) -> io::Result<()> {
        background_into(&mut self.bg, &self.cards);
        self.canvas.data.copy_from_slice(&self.bg.data);
        for s in &mut self.slots[..self.visible_slots] {
            render_into_scratch(s, &self.bg);
            s.dirty = false;
            self.canvas.paste(&s.scratch, s.bx.0, s.bx.1);
            if let Some(last) = s.last.as_mut() {
                std::mem::swap(&mut s.scratch, last);
            } else {
                s.last = Some(s.scratch.clone());
            }
        }
        self.display
            .as_mut()
            .expect("connected")
            .show_full(&self.canvas)
    }

    fn theme_stamp(&self) -> Option<SystemTime> {
        theme::theme_path(&self.theme_name)
            .ok()
            .and_then(|p| file_mtime(&p))
    }

    /// Hot-reload the active layout TOML on disk without tearing down the USB connection.
    fn reload_layout(&mut self, now: f64) -> io::Result<()> {
        let Some(path) = self.layout_file.clone() else {
            return Ok(());
        };
        let stamp = file_mtime(&path);
        if stamp == self.layout_mtime {
            return Ok(());
        }
        self.layout_mtime = stamp;
        log::info(&format!("layout changed; reloading {}", path.display()));
        let cfg = match load_config(&path, false) {
            Ok(c) => c,
            Err(e) => {
                log::warning(&format!("layout reload failed; keeping current layout: {e}"));
                return Ok(());
            }
        };
        if cfg.display.contains_key("animation") {
            log::warning("layout reload failed: animation is not supported; keeping current layout");
            return Ok(());
        }
        let brightness = match brightness_value(&cfg.display, "brightness", Some(50)) {
            Ok(Some(v)) => v,
            Ok(None) => 50,
            Err(e) => {
                log::warning(&format!("layout reload failed: {e}; keeping current layout"));
                return Ok(());
            }
        };
        let dim_brightness = match brightness_value(&cfg.display, "dim_brightness", Some(10)) {
            Ok(Some(v)) => v,
            Ok(None) => 10,
            Err(e) => {
                log::warning(&format!("layout reload failed: {e}; keeping current layout"));
                return Ok(());
            }
        };
        let night_brightness = match brightness_value(&cfg.display, "night_brightness", None) {
            Ok(v) => v,
            Err(e) => {
                log::warning(&format!("layout reload failed: {e}; keeping current layout"));
                return Ok(());
            }
        };
        let loc = if night_brightness.is_some() {
            match location(&cfg.display, &cfg.slots) {
                Ok(l) => l,
                Err(e) => {
                    log::warning(&format!("layout reload failed: {e}; keeping current layout"));
                    return Ok(());
                }
            }
        } else {
            None
        };
        if let Err(e) = apply_display_theme(&cfg.display) {
            log::warning(&format!("layout theme reload failed; keeping current layout: {e}"));
            return Ok(());
        }
        self.generation = self.generation.wrapping_add(1);
        self.cfg = cfg.display;
        self.visible_slots = cfg.slots.len();
        self.slots = cfg.slots;
        self.sync_companion_widgets();
        self.cards = cfg.cards;
        self.day_brightness = brightness;
        self.brightness = brightness;
        self.dim_brightness = dim_brightness;
        self.night_brightness = night_brightness;
        self.location = loc;
        self.follow_session = truthy(&self.cfg, "follow_session", true) && self.preview.is_none();
        if !self.follow_session {
            self.mode = Mode::On;
        }
        if let Some(c) = &self.companion {
            c.set_away(!self.follow_session || self.mode != Mode::On);
        }
        self.theme_name = self
            .cfg
            .get("theme")
            .and_then(|v| v.as_str())
            .unwrap_or("current")
            .to_string();
        self.theme_mtime = self.theme_stamp();
        self.next_sun_check = 0.0;
        self.update_sun(now);
        let level = self.brightness_for(self.mode);
        if let Some(d) = self.display.as_mut() {
            d.set_brightness(level)?;
        }
        if self.screen_visible() {
            self.repaint()?;
        }
        Ok(())
    }

    /// Every couple of seconds: follow lock/screensaver state, theme changes, and layout edits.
    fn watch_session(&mut self, now: f64) -> io::Result<()> {
        self.check_clock(now);
        if self.update_sun(now)
            && self.mode == Mode::On
            && let Some(d) = self.display.as_mut()
        {
            log::info(&format!("brightness {} (sun)", self.brightness));
            d.set_brightness(self.brightness)?;
        }
        if now < self.next_session_check {
            return Ok(());
        }
        self.next_session_check = now + 2.0;
        if self.follow_session && !self.session_in_flight {
            self.session_in_flight = true;
            let tx = self.tx.clone();
            self.pool.spawn(move || {
                let _ = tx.send(Event::Session(session::mode()));
            });
        }
        self.reload_layout(now)?;
        let stamp = self.theme_stamp();
        if stamp != self.theme_mtime {
            log::info(&format!("theme changed; reloading {}", self.theme_name));
            match theme::load(&self.theme_name, None) {
                Err(e) => log::warning(&format!(
                    "theme reload failed; retaining current colors: {e}"
                )),
                Ok(()) => {
                    self.theme_mtime = stamp;
                    if self.screen_visible() {
                        self.repaint()?;
                    }
                }
            }
        }
        Ok(())
    }

    fn handle_event(&mut self, ev: Event, now: f64) -> io::Result<()> {
        match ev {
            Event::SlotDone { generation, idx } => {
                if generation != self.generation {
                    return Ok(());
                }
                if let Some(s) = self.slots.get_mut(idx) {
                    s.in_flight = false;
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
                    s.next_due = (((now / iv).floor() + 1.0) * iv).max(now + 0.01);
                    s.next_frame = 0.0; // new data may need a faster animation cadence
                    if s.widget.kind() == "agents"
                        && let Some(c) = &self.companion
                    {
                        c.observe_agents();
                    }
                }
            }
            Event::Session(new) => {
                self.session_in_flight = false;
                if self.follow_session && new != self.mode {
                    self.apply_mode(new)?;
                }
            }
            Event::DisplayOpened { level, result } => {
                self.opening_display = false;
                let mut display = result?;
                let current_level = self.brightness_for(self.mode);
                if current_level != level {
                    display.set_brightness(current_level)?;
                }
                self.display = Some(Box::new(display));
                if self.screen_visible() {
                    self.repaint()?;
                }
                if self.next_display_retry.take().is_some() {
                    log::info("display reconnected");
                }
                self.display_down_since = None;
                self.replug_hinted = false;
            }
        }
        Ok(())
    }

    fn drain_events(&mut self, now: f64) -> io::Result<()> {
        while let Ok(ev) = self.rx.try_recv() {
            self.handle_event(ev, now)?;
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
        if let Some(c) = &self.companion {
            c.set_away(!self.follow_session || new != Mode::On);
        }
        let level = self.brightness_for(new);
        if let Some(display) = self.display.as_mut() {
            display.set_brightness(level)?;
            if was_off && new != Mode::Off {
                self.repaint()?; // frames were skipped while off
            }
        }
        Ok(())
    }

    fn schedule(&mut self, now: f64) {
        self.check_clock(now);
        let epoch = self.generation;
        let screen_visible = self.screen_visible();
        for (idx, s) in self.slots.iter_mut().enumerate() {
            let visible = screen_visible && idx < self.visible_slots;
            if !visible && !(self.companion.is_some() && companion::shares(s.widget.kind())) {
                continue;
            }
            if !s.in_flight && now >= s.next_due {
                s.in_flight = true;
                let w = s.widget.clone();
                let tx = self.tx.clone();
                self.pool.spawn(move || {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.update()));
                    if r.is_err() {
                        log::error(&format!("{}.update failed", w.kind()));
                    }
                    let _ = tx.send(Event::SlotDone {
                        generation: epoch,
                        idx,
                    });
                });
            }
            if visible && s.widget.frame_interval().is_some() && s.ready && now >= s.next_frame {
                // animation: redraw, don't re-fetch
                s.dirty = true;
                s.next_frame = s.widget.next_frame(now);
            }
        }
    }

    /// Next deadline so the main loop sleeps until work is actually due.
    fn next_wait(&self, now: f64, stop_at: Option<Instant>) -> Duration {
        let mut due = self.next_session_check.min(self.next_memory_check);
        if self.location.is_some() && self.night_brightness.is_some() {
            due = due.min(self.next_sun_check);
        }
        let screen_visible = self.screen_visible();
        for (idx, s) in self.slots.iter().enumerate() {
            let visible = screen_visible && idx < self.visible_slots;
            if visible || (self.companion.is_some() && companion::shares(s.widget.kind())) {
                if !s.in_flight {
                    due = due.min(s.next_due);
                }
                if visible && s.widget.frame_interval().is_some() && s.ready {
                    due = due.min(s.next_frame);
                }
            }
        }
        let mut wait = Duration::from_secs_f64((due - now).max(0.0)).min(MAX_IDLE_WAIT);
        if let Some(end) = stop_at {
            wait = wait.min(end.saturating_duration_since(Instant::now()));
        }
        if self.display.is_none()
            && !self.opening_display
            && let Some(retry) = self.next_display_retry
        {
            wait = wait.min(retry.saturating_duration_since(Instant::now()));
        }
        wait
    }

    fn flush(&mut self) -> io::Result<()> {
        let display = self.display.as_mut().expect("connected");
        for s in &mut self.slots[..self.visible_slots] {
            if !s.dirty {
                continue;
            }
            s.dirty = false;
            let (x, y, _, _) = s.bx;
            render_into_scratch(s, &self.bg);
            let bbox = match &s.last {
                None => Some((0, 0, s.scratch.w, s.scratch.h)),
                Some(last) => s.scratch.diff_bbox(last),
            };
            if let Some((x0, y0, x1, y1)) = bbox {
                s.scratch.crop_into(&mut self.crop_buf, x0, y0, x1, y1);
                self.canvas.paste(&self.crop_buf, x + x0, y + y0);
                if let Some(last) = s.last.as_mut() {
                    std::mem::swap(&mut s.scratch, last);
                } else {
                    s.last = Some(s.scratch.clone());
                }
                if !display.needs_full() {
                    display.show_region(&self.crop_buf, x + x0, y + y0)?;
                }
            } else if let Some(last) = s.last.as_mut() {
                std::mem::swap(&mut s.scratch, last);
            } else {
                s.last = Some(s.scratch.clone());
            }
        }
        if display.needs_full() {
            display.show_full(&self.canvas)?;
        }
        Ok(())
    }

    pub fn run(&mut self, once: bool, sample: bool, duration: Option<f64>) -> Result<(), String> {
        if sample {
            for s in &mut self.slots {
                s.widget.sample();
                s.ready = true;
                s.dirty = false;
            }
        }
        if sample || (self.preview.is_some() && !once) {
            self.connect().map_err(|e| e.to_string())?;
        }
        if !RUNNING.load(Ordering::SeqCst) {
            return Ok(());
        }
        if sample {
            return Ok(());
        }
        if once {
            if self.display.is_none() {
                // Non-preview hardware --once runs still connect first if no display open yet
                self.connect().map_err(|e| e.to_string())?;
            }
            let epoch = self.generation;
            let total = self.slots.len();
            for (idx, s) in self.slots.iter_mut().enumerate() {
                s.in_flight = true;
                let w = s.widget.clone();
                let tx = self.tx.clone();
                self.pool.spawn(move || {
                    let r =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.update_once()));
                    if r.is_err() {
                        log::error(&format!("{}.update_once failed", w.kind()));
                    }
                    let _ = tx.send(Event::SlotDone {
                        generation: epoch,
                        idx,
                    });
                });
            }
            let deadline = Instant::now() + Duration::from_secs(60);
            let mut finished = 0usize;
            while finished < total && RUNNING.load(Ordering::SeqCst) {
                let left = deadline
                    .saturating_duration_since(Instant::now())
                    .min(MAX_IDLE_WAIT);
                if left.is_zero() {
                    break;
                }
                match self.rx.recv_timeout(left) {
                    Ok(Event::SlotDone { generation, idx }) if generation == epoch => {
                        if let Some(s) = self.slots.get_mut(idx) {
                            s.in_flight = false;
                            s.ready = true;
                            s.dirty = true;
                        }
                        finished += 1;
                    }
                    Ok(_) => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if Instant::now() >= deadline {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            let pending = total.saturating_sub(finished);
            if pending > 0 {
                log::warning(&format!(
                    "{pending} widget update(s) did not finish within 60 seconds"
                ));
            }
            if self.display.is_none() {
                self.connect().map_err(|e| e.to_string())?;
                return Ok(());
            }
            return self.flush().map_err(|e| e.to_string());
        }
        let stop_at = duration.map(|d| Instant::now() + Duration::from_secs_f64(d.max(0.0)));
        while RUNNING.load(Ordering::SeqCst) {
            if stop_at.is_some_and(|end| Instant::now() >= end) {
                break;
            }
            let t = now();
            let step = (|| -> io::Result<()> {
                self.drain_events(t)?;
                if let Some(c) = &self.companion {
                    c.tick();
                }
                self.watch_session(t)?;
                self.schedule(t);
                self.open_display_when_due();
                if self.screen_visible() {
                    self.flush()?;
                }
                Ok(())
            })();
            if let Err(e) = step {
                self.display_failed(e)?;
            }
            if t >= self.next_memory_check {
                self.next_memory_check = t + MEMORY_CHECK_SECONDS;
                if !self.check_memory() {
                    return Err("memory limit exceeded; exiting for a clean restart".into());
                }
            }
            let wait = self.next_wait(now(), stop_at);
            if !wait.is_zero()
                && let Ok(ev) = self.rx.recv_timeout(wait)
                && let Err(e) = self.handle_event(ev, now())
            {
                self.display_failed(e)?;
            }
        }
        Ok(())
    }

    /// Log the heap before and after handing freed memory back to the OS: a drop means
    /// allocator fragmentation, a heap that stays high means a leak. False past the limit.
    fn check_memory(&self) -> bool {
        let Some(before) = sys::anon_kb() else {
            return true;
        };
        unsafe { libc::malloc_trim(0) };
        let after = sys::anon_kb().unwrap_or(before);
        let mb = |kb: u64| kb as f64 / 1024.0;
        log::info(&format!(
            "memory {:.1} MB ({:.1} MB after trim)",
            mb(before),
            mb(after)
        ));
        if after > MEMORY_LIMIT_KB {
            log::error(&format!(
                "memory {:.0} MB is past the {:.0} MB limit; restarting",
                mb(after),
                mb(MEMORY_LIMIT_KB)
            ));
            return false;
        }
        true
    }

    /// On exit: don't leave a frozen dashboard lit (unless it was a one-shot render).
    pub fn close(&mut self, once: bool) {
        if let Some(c) = &self.companion {
            c.shutdown();
        }
        if let Some(d) = self.display.as_mut()
            && !once
        {
            let _ = d.set_brightness(0);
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

    #[test]
    fn font_scale_validation() {
        assert_eq!(font_scale(None).unwrap(), None);
        assert_eq!(
            font_scale(Some(&toml::Value::String("match".into()))).unwrap(),
            None
        );
        assert_eq!(
            font_scale(Some(&toml::Value::String("0.8".into()))).unwrap(),
            Some(0.8)
        );
        for value in [
            toml::Value::Integer(0),
            toml::Value::Float(-1.0),
            toml::Value::Float(f64::NAN),
            toml::Value::Float(f64::INFINITY),
            toml::Value::Float(4.1),
            toml::Value::Boolean(true),
        ] {
            assert!(font_scale(Some(&value)).is_err());
        }
    }

    #[test]
    fn margin_rejects_out_of_range_and_wrapping_values() {
        assert_eq!(margin(None).unwrap(), None);
        assert_eq!(margin(Some(&toml::Value::Integer(40))).unwrap(), Some(40));
        for value in [-1, 41, i64::MAX] {
            assert!(margin(Some(&toml::Value::Integer(value))).is_err());
        }
    }

    #[test]
    fn invalid_config_fixtures_are_rejected() {
        for bad in [
            "[[widget]]\ntype = \"clock\"\nbox = [0, 0, 100, 100]\n[[widget]]\ntype = \"clock\"\nbox = [50, 0, 100, 100]\n",
            "[[widget]]\ntype = \"clock\"\nbox = [0, 0, 100, 100]\nframe = false\n",
            "[[widget]]\ntype = \"unknown\"\nbox = [0, 0, 100, 100]\n",
            // options that used to divide by zero, loop forever or panic while drawing
            "[[widget]]\ntype = \"agents\"\nbox = [0, 0, 100, 100]\nrow_height = 0\n",
            "[[widget]]\ntype = \"agents\"\nbox = [0, 0, 100, 100]\nmax_rows = -1\n",
            "[[widget]]\ntype = \"cpu\"\nbox = [0, 0, 100, 100]\nwatt_digits = 0\n",
            "[[widget]]\ntype = \"gpu\"\nbox = [0, 0, 100, 100]\ncolor = \"chartreuse\"\n",
        ] {
            assert!(load_config_str(bad, true).is_err(), "expected error for: {bad}");
        }
    }

    #[test]
    fn worker_shutdown_lets_go_of_a_job_that_outlasts_the_drain() {
        // Regression: shutdown joined every worker, so the exit waited out slow fetches.
        let pool = WorkerPool::new(1);
        let (started, start) = mpsc::channel();
        pool.spawn(Box::new(move || {
            started.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(20));
        }));
        start.recv_timeout(Duration::from_secs(2)).unwrap();
        let began = Instant::now();
        drop(pool);
        let took = began.elapsed();
        assert!(took >= POOL_DRAIN && took < POOL_DRAIN + Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn worker_shutdown_waits_for_running_jobs_and_discards_queued_jobs() {
        let pool = WorkerPool::new(1);
        let shared = pool.state.clone();
        let (started, start) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let (queued, ran_queued) = mpsc::channel();
        let (dropped, drop_done) = mpsc::channel();
        let deadline = Duration::from_secs(2);

        pool.spawn(Box::new(move || {
            started.send(()).unwrap();
            released.recv_timeout(deadline).unwrap();
        }));
        start.recv_timeout(deadline).unwrap();
        pool.spawn(Box::new(move || queued.send(()).unwrap()));
        let shutdown = std::thread::spawn(move || {
            drop(pool);
            dropped.send(()).unwrap();
        });

        let (lock, changed) = &*shared;
        let (state, _) = changed
            .wait_timeout_while(lock.lock().unwrap(), deadline, |state| !state.closed)
            .unwrap();
        let closed = state.closed;
        drop(state);
        let returned_early = drop_done.recv_timeout(Duration::from_millis(30)).is_ok();
        release.send(()).unwrap();
        shutdown.join().unwrap();

        assert!(closed, "shutdown never closed the work queue");
        assert!(!returned_early, "shutdown returned while a job was running");
        assert!(ran_queued.try_recv().is_err(), "shutdown ran a queued job");
    }

    #[test]
    fn all_committed_layouts_render_sample_data_and_keep_memory_flat() {
        let _font = theme::TEST_FONT_LOCK.lock().unwrap();
        let mut layouts: Vec<PathBuf> = std::fs::read_dir(LAYOUTS)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
            .collect();
        layouts.sort();
        assert!(!layouts.is_empty());

        let out = std::env::temp_dir().join(format!("turzx-test-{}.png", std::process::id()));
        for path in &layouts {
            let cfg = load_config(path, true).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            // Fall back to the built-in default palette when Omarchy theme files are absent
            // (e.g. headless CI or sandboxed test runs), while still validating font/margin.
            if let Err(e) = apply_display_theme(&cfg.display) {
                assert!(
                    e.contains("colors.toml") || e.contains("No such file"),
                    "{}: unexpected theme error: {e}",
                    path.display()
                );
                let scale = font_scale(cfg.display.get("font_scale")).unwrap();
                let m = margin(cfg.display.get("margin")).unwrap();
                let font = cfg.display.get("font").and_then(|v| v.as_str());
                let _ = theme::use_font(font, scale);
                theme::set_margin(m);
            }
            let mut app = App::new(
                cfg,
                Some(path.clone()),
                Some(out.to_string_lossy().into_owned()),
            )
            .unwrap();
            app.run(true, true, None)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(out.exists(), "preview not written for {}", path.display());
        }

        // Stress-test 40 repeated redraws of compact5 to ensure buffer reuse keeps memory flat.
        let compact5 = Path::new(LAYOUTS).join("compact5.toml");
        let cfg = load_config(&compact5, true).unwrap();
        let _ = apply_display_theme(&cfg.display);
        let mut app = App::new(
            cfg,
            Some(compact5),
            Some(out.to_string_lossy().into_owned()),
        )
        .unwrap();
        app.connect().unwrap();
        for s in &mut app.slots {
            s.widget.sample();
            s.ready = true;
            s.dirty = true;
        }
        app.flush().unwrap();
        let initial_caps: Vec<usize> = app.slots.iter().map(|s| s.scratch.data.capacity()).collect();
        unsafe { libc::malloc_trim(0) };
        let rss_before = sys::anon_kb().unwrap_or(0);
        for _ in 0..40 {
            for s in &mut app.slots {
                s.dirty = true;
            }
            app.flush().unwrap();
        }
        unsafe { libc::malloc_trim(0) };
        let rss_after = sys::anon_kb().unwrap_or(0);
        let after_caps: Vec<usize> = app.slots.iter().map(|s| s.scratch.data.capacity()).collect();
        assert_eq!(initial_caps, after_caps, "slot scratch buffers reallocated");
        // Allow small allocator variance, fail on any runaway growth (> 8 MB over 40 frames).
        assert!(
            rss_after.saturating_sub(rss_before) < 8 * 1024,
            "anonymous RSS grew from {rss_before} kB to {rss_after} kB over 40 frames"
        );
        let _ = std::fs::remove_file(&out);
    }

    type RecordedRegions = Arc<Mutex<Vec<(i32, i32, i32, i32)>>>;

    #[derive(Default)]
    struct RecordingDisplay {
        fulls: Arc<Mutex<usize>>,
        regions: RecordedRegions,
        brightness: Arc<Mutex<Vec<i64>>>,
        needs_full: bool,
        fail_region: bool,
    }

    impl Display for RecordingDisplay {
        fn show_full(&mut self, _image: &Image) -> io::Result<()> {
            *self.fulls.lock().unwrap() += 1;
            self.needs_full = false;
            Ok(())
        }

        fn show_region(&mut self, image: &Image, x: i32, y: i32) -> io::Result<()> {
            self.regions.lock().unwrap().push((x, y, image.w, image.h));
            if self.fail_region {
                self.needs_full = true;
            }
            Ok(())
        }

        fn set_brightness(&mut self, percent: i64) -> io::Result<()> {
            self.brightness.lock().unwrap().push(percent);
            Ok(())
        }

        fn needs_full(&self) -> bool {
            self.needs_full
        }
    }

    #[test]
    fn layout_reload_applies_dim_level_and_can_wake_a_locked_display() {
        let _font = theme::TEST_FONT_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("turzx-session-reload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("colors.toml"), "").unwrap();
        let layout = dir.join("layout.toml");
        let mut app = App::new(load_config_str("", true).unwrap(), None, None).unwrap();
        let display = RecordingDisplay::default();
        let levels = display.brightness.clone();
        app.display = Some(Box::new(display));
        app.layout_file = Some(layout.clone());
        for (follow, mode, expected) in [(true, Mode::Dim, 17), (false, Mode::Off, 58)] {
            std::fs::write(&layout, format!(
                "[display]\ntheme = {dir:?}\nfollow_session = {follow}\ndim_brightness = 17\nbrightness = 58\n"
            )).unwrap();
            app.layout_mtime = None;
            app.mode = mode;
            app.reload_layout(now()).unwrap();
            assert_eq!(levels.lock().unwrap().last(), Some(&expected));
        }
        app.handle_event(Event::Session(Mode::Off), now()).unwrap();
        assert!(app.screen_visible(), "a late lock result turned the screen off again");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn flush_sends_only_changed_bounding_box_and_coalesces_resend_into_one_full_frame() {
        let _font = theme::TEST_FONT_LOCK.lock().unwrap();
        let cfg = load_config_str(
            r#"
            [display]
            follow_session = false

            [[widget]]
            type = "burn"
            box = [0, 0, 200, 40]

            [[widget]]
            type = "burn"
            box = [0, 40, 200, 40]
            "#,
            false,
        )
        .unwrap();
        let mut app = App::new(cfg, None, None).unwrap();
        let d1 = RecordingDisplay::default();
        let r1 = d1.regions.clone();
        let f1 = d1.fulls.clone();
        app.display = Some(Box::new(d1));
        for s in &mut app.slots {
            s.ready = true;
            s.dirty = true;
        }
        app.flush().unwrap();
        assert_eq!(*f1.lock().unwrap(), 0);
        assert_eq!(r1.lock().unwrap().as_slice(), &[(0, 0, 200, 40), (0, 40, 200, 40)]);

        // Force slot 0 dirty + trigger fail_region -> needs_full, coalescing slot 1 into one show_full.
        let d2 = RecordingDisplay {
            fail_region: true,
            ..Default::default()
        };
        let r2 = d2.regions.clone();
        let f2 = d2.fulls.clone();
        app.display = Some(Box::new(d2));
        app.slots[0].widget.sample();
        app.slots[0].dirty = true;
        app.slots[1].widget.sample();
        app.slots[1].dirty = true;
        app.flush().unwrap();
        assert_eq!(r2.lock().unwrap().len(), 1);
        assert_eq!(*f2.lock().unwrap(), 1);
        assert_eq!(app.slots[0].last.as_ref().map(|i| (i.w, i.h)), Some((200, 40)));
        assert_eq!(app.slots[1].last.as_ref().map(|i| (i.w, i.h)), Some((200, 40)));
    }

    #[test]
    fn failed_font_in_apply_display_theme_leaves_prior_theme_unchanged() {
        let _font = theme::TEST_FONT_LOCK.lock().unwrap();
        let before = theme::current();
        let bad_dir = std::env::temp_dir().join(format!("turzx-badfont-theme-{}", std::process::id()));
        std::fs::create_dir_all(&bad_dir).unwrap();
        std::fs::write(bad_dir.join("colors.toml"), "accent = \"#123456\"\n").unwrap();
        let cfg: toml::Table = format!(
            "theme = {bad_dir:?}\nfont = \"TurzxNoSuchFontFamily123\"\n"
        )
        .parse()
        .unwrap();
        assert!(apply_display_theme(&cfg).is_err());
        assert_eq!(theme::current().accent, before.accent);
        let _ = std::fs::remove_dir_all(&bad_dir);
    }

    #[test]
    fn backward_wall_clock_jump_resets_widget_session_sun_and_memory_deadlines() {
        let _font = theme::TEST_FONT_LOCK.lock().unwrap();
        let cfg = load_config_str(
            r#"
            [display]
            follow_session = false

            [[widget]]
            type = "burn"
            box = [0, 0, 200, 40]
            "#,
            false,
        )
        .unwrap();
        let mut app = App::new(cfg, None, None).unwrap();
        app.check_clock(2000.0);
        app.next_session_check = 2002.0;
        app.next_sun_check = 2060.0;
        app.next_memory_check = 5600.0;
        app.slots[0].next_due = 2005.0;
        app.slots[0].next_frame = 2001.0;

        app.check_clock(1000.0);
        assert_eq!(app.next_session_check, 0.0);
        assert_eq!(app.next_sun_check, 0.0);
        assert_eq!(app.next_memory_check, 0.0);
        assert_eq!(app.slots[0].next_due, 0.0);
        assert_eq!(app.slots[0].next_frame, 0.0);
    }
}
