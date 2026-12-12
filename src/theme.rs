//! Colors, fonts and the small drawing primitives shared by widgets (the Python
//! `turzx.theme`). Widgets draw through a `D`: the widget's image plus the palette and
//! spacing in force for this frame.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use crate::draw;
use crate::img::{Filter, Image, Rgb};
use crate::text::Font;

const ICON_CLAUDE: &[u8] = include_bytes!("../assets/claude.png");
const ICON_CODEX: &[u8] = include_bytes!("../assets/codex.png");
const ICON_AGY: &[u8] = include_bytes!("../assets/agy.png");

#[derive(Clone, Debug)]
pub struct Theme {
    pub bg: Rgb,
    pub card: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub track: Rgb,
    pub accent: Rgb,
    pub green: Rgb,
    pub yellow: Rgb,
    pub orange: Rgb,
    pub red: Rgb,
    pub cyan: Rgb,
    pub magenta: Rgb,
    /// Inner padding of a card from its box edge (the card itself is inset 2 px).
    pub pad: i32,
    /// [display] margin: ink to card edge on every side; None keeps the legacy spacing.
    pub margin: Option<i32>,
    pub muted_lift: f64,
}

// Tokyo Night defaults; load() overwrites these from an Omarchy theme.
const DEFAULT: Theme = Theme {
    bg: [14, 14, 20],
    card: [26, 27, 38],
    text: [192, 202, 245],
    muted: [86, 95, 137],
    track: [41, 46, 66],
    accent: [122, 162, 247],
    green: [158, 206, 106],
    yellow: [224, 175, 104],
    orange: [255, 158, 100],
    red: [247, 118, 142],
    cyan: [13, 185, 215],
    magenta: [187, 154, 247],
    pad: 14,
    margin: None,
    muted_lift: 0.0,
};

static THEME: RwLock<Theme> = RwLock::new(DEFAULT);

/// The theme as it is now (palette, spacing).
pub fn current() -> Theme {
    THEME.read().unwrap_or_else(|e| e.into_inner()).clone()
}

impl Theme {
    /// Palette color by role name ("accent", "cyan", ...).
    pub fn role(&self, name: &str) -> Result<Rgb, String> {
        Ok(match name.to_ascii_lowercase().as_str() {
            "bg" => self.bg,
            "card" => self.card,
            "text" => self.text,
            "muted" => self.muted,
            "track" => self.track,
            "accent" => self.accent,
            "green" => self.green,
            "yellow" => self.yellow,
            "orange" => self.orange,
            "red" => self.red,
            "cyan" => self.cyan,
            "magenta" => self.magenta,
            _ => return Err(format!("unknown color role {name:?}")),
        })
    }

    pub fn level_color(&self, pct: f64) -> Rgb {
        if pct >= 80.0 {
            self.red
        } else if pct >= 50.0 {
            self.yellow
        } else {
            self.green
        }
    }

    /// Cache hit health: green >= 90 %, yellow >= 70 %, red below; muted when unknown.
    pub fn cache_color(&self, pct: Option<f64>) -> Rgb {
        match pct {
            None => self.muted,
            Some(p) if p >= 90.0 => self.green,
            Some(p) if p >= 70.0 => self.yellow,
            Some(_) => self.red,
        }
    }

    pub fn threshold_color(&self, v: Option<f64>, warn: f64, crit: f64) -> Rgb {
        match v {
            Some(v) if v >= warn => {
                if v >= crit {
                    self.red
                } else {
                    self.yellow
                }
            }
            _ => self.text,
        }
    }

    /// Gradual warning color: base until `start` (default warn/2), fading to yellow at
    /// warn, then to red at crit.
    pub fn ramp(
        &self,
        value: f64,
        warn: f64,
        crit: f64,
        base: Option<Rgb>,
        start: Option<f64>,
    ) -> Rgb {
        let base = base.unwrap_or(self.text);
        let start = start.unwrap_or(warn / 2.0);
        if value <= start {
            base
        } else if value <= warn {
            blend(
                base,
                self.yellow,
                (value - start) / (warn - start).max(1e-9),
            )
        } else if value <= crit {
            blend(
                self.yellow,
                self.red,
                (value - warn) / (crit - warn).max(1e-9),
            )
        } else {
            self.red
        }
    }
}

const OMARCHY_THEMES: [&str; 2] = [".config/omarchy/themes", "/usr/share/omarchy/themes"];
const CURRENT_THEME: &str = ".local/state/omarchy/current/theme/colors.toml";

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// colors.toml for an Omarchy theme name, or the active theme for "current".
pub fn theme_path(name: &str) -> Result<PathBuf, String> {
    if name == "current" {
        return Ok(home().join(CURRENT_THEME));
    }
    let bases: Vec<PathBuf> = OMARCHY_THEMES.iter().map(|b| home().join(b)).collect();
    for base in &bases {
        let path = base.join(name).join("colors.toml");
        if path.exists() {
            return Ok(path);
        }
    }
    let list: Vec<String> = bases.iter().map(|p| p.display().to_string()).collect();
    Err(format!(
        "Omarchy theme {name:?} not found in {}",
        list.join(", ")
    ))
}

fn hex(c: &toml::Value) -> Result<Rgb, String> {
    let Some(s) = c.as_str() else {
        return Err(format!("theme color must be a hex string, got {c}"));
    };
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 || !s.is_ascii() {
        return Err(format!("theme color must have six hex digits, got {s:?}"));
    }
    let mut out = [0u8; 3];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)
            .map_err(|e| format!("bad theme color {s:?}: {e}"))?;
    }
    Ok(out)
}

fn load_from_str(text: &str, lift: Option<f64>) -> Result<Theme, String> {
    if let Some(lift) = lift
        && !(0.0..=1.0).contains(&lift)
    {
        return Err("muted_lift must be between 0 and 1".into());
    }
    let colors: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let cur = current();
    let mut t = DEFAULT.clone();
    t.pad = cur.pad;
    t.margin = cur.margin;
    t.muted_lift = lift.unwrap_or(cur.muted_lift);
    let mut muted = None;
    let roles: [(&str, &mut Rgb); 12] = [
        ("darker_background", &mut t.bg),
        ("background", &mut t.card),
        ("bright_foreground", &mut t.text),
        ("dark_foreground", &mut t.muted),
        ("selection", &mut t.track),
        ("accent", &mut t.accent),
        ("green", &mut t.green),
        ("yellow", &mut t.yellow),
        ("bright_yellow", &mut t.orange),
        ("red", &mut t.red),
        ("bright_cyan", &mut t.cyan),
        ("bright_magenta", &mut t.magenta),
    ];
    let mut parsed = Vec::new();
    for (key, slot) in roles {
        if let Some(v) = colors.get(key) {
            let c = hex(v)?;
            if key == "dark_foreground" {
                muted = Some(c);
            }
            parsed.push((slot, c));
        }
    }
    for (slot, c) in parsed {
        *slot = c;
    }
    if t.muted_lift != 0.0 && (muted.is_some() || t.muted_lift != DEFAULT.muted_lift) {
        t.muted = blend(t.muted, t.text, t.muted_lift);
    }
    Ok(t)
}

/// Adopt the palette of an Omarchy theme, e.g. "tokyo-night" or "current". `lift` (kept
/// for later reloads) brightens MUTED toward TEXT: the theme's dark foreground is dimmer
/// on the panel than on a monitor.
pub fn load(name: &str, lift: Option<f64>) -> Result<(), String> {
    if let Some(lift) = lift
        && !(0.0..=1.0).contains(&lift)
    {
        return Err("muted_lift must be between 0 and 1".into());
    }
    let path = theme_path(name)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    // parse every role before publishing any colors, so a broken edit leaves the
    // previous palette intact while the theme file is being rewritten
    let t = load_from_str(&text, lift).map_err(|e| format!("{}: {e}", path.display()))?;
    *THEME.write().unwrap_or_else(|e| e.into_inner()) = t;
    Ok(())
}

/// [display] margin: every card keeps its content `margin` px from its edges, on all four
/// sides (the card is inset 2 px in its box, so PAD becomes margin + 2).
pub fn set_margin(margin: Option<i32>) {
    let mut t = THEME.write().unwrap_or_else(|e| e.into_inner());
    t.margin = margin;
    t.pad = margin.map_or(14, |m| m + 2);
}

// ---- fonts ----------------------------------------------------------------

const DEFAULT_FONTS: [&str; 2] = [
    "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
    "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf",
];
/// Layout sizes are tuned to JetBrains Mono, whose characters are 0.6 em wide. Another
/// font is scaled so its characters are that wide too.
const REFERENCE_ADVANCE: f64 = 0.6;

pub const WEIGHTS: [&str; 2] = ["regular", "bold"];

// Keep rendered assertions from racing with tests that switch the process-wide font.
#[cfg(test)]
pub(crate) static TEST_FONT_LOCK: Mutex<()> = Mutex::new(());

struct Fonts {
    paths: [String; 2],
    scale: f64,
    cache: HashMap<(u64, usize), Arc<Font>>,
}

fn fonts() -> &'static Mutex<Fonts> {
    static FONTS: OnceLock<Mutex<Fonts>> = OnceLock::new();
    FONTS.get_or_init(|| {
        Mutex::new(Fonts {
            paths: DEFAULT_FONTS.map(String::from),
            scale: 1.0,
            cache: HashMap::new(),
        })
    })
}

/// Font file for a family and style via fontconfig; error if it would fall back to another.
pub(crate) fn fc_file(family: &str, style: &str) -> Result<String, String> {
    let query = format!("{family}:style={style}");
    let (out, code) =
        crate::util::run("fc-match", &["-f", "%{family}\t%{file}", &query], 5.0, None, None)
            .ok_or_else(|| "fc-match failed or timed out".to_string())?;
    if code != 0 {
        return Err(format!("fc-match exited with status {code}"));
    }
    let (families, path) = out.split_once('\t').unwrap_or((&out, ""));
    let ok = families
        .split(',')
        .any(|f| f.trim().eq_ignore_ascii_case(family));
    if !ok || path.is_empty() {
        return Err(format!("font {family:?} ({style}) is not installed"));
    }
    Ok(path.to_string())
}

/// Draw with a monospaced font family found by fontconfig (a Nerd Font, so the icons are
/// there). `scale` None sizes it to JetBrains Mono's character width; a number scales it
/// by that. No family keeps JetBrains Mono.
pub fn use_font(family: Option<&str>, scale: Option<f64>) -> Result<(), String> {
    if scale.is_some_and(|v| !v.is_finite() || v <= 0.0 || v > 4.0) {
        return Err("font_scale must be \"match\" or a finite number above 0 and at most 4".into());
    }
    let paths = match family {
        Some(f) if !f.is_empty() => [fc_file(f, "Regular")?, fc_file(f, "Bold")?],
        _ => DEFAULT_FONTS.map(String::from),
    };
    let value = match scale {
        None => {
            let probe = Font::open(&paths[0], 1000, 1000.0)?;
            let adv = probe.length("0");
            if adv <= 0.0 || !adv.is_finite() {
                return Err("font advance for '0' is invalid".into());
            }
            REFERENCE_ADVANCE * 1000.0 / adv
        }
        Some(v) => v,
    };
    let mut f = fonts().lock().unwrap_or_else(|e| e.into_inner());
    f.paths = paths;
    f.scale = value;
    f.cache.clear();
    Ok(())
}

pub fn weight_index(weight: &str) -> usize {
    WEIGHTS.iter().position(|w| *w == weight).unwrap_or(0)
}

/// The UI font at a layout size (scaled by the font scale to render).
pub fn font(size: f64, weight: &str) -> Arc<Font> {
    let wi = weight_index(weight);
    let mut f = fonts().lock().unwrap_or_else(|e| e.into_inner());
    let key = ((size + 0.0).to_bits(), wi);
    if let Some(font) = f.cache.get(&key) {
        return font.clone();
    }
    let px_size = px(size * f.scale).max(1);
    let font = Arc::new(Font::open(&f.paths[wi], px_size, size).unwrap_or_else(|e| panic!("{e}")));
    if f.cache.len() >= 128 {
        f.cache.clear();
    }
    f.cache.insert(key, font.clone());
    font
}

pub fn bold(size: f64) -> Arc<Font> {
    font(size, "bold")
}

pub fn regular(size: f64) -> Arc<Font> {
    font(size, "regular")
}

/// A font's layout size: what to derive related sizes from (`size` is the rendered size).
pub fn size_of(f: &Font) -> f64 {
    f.layout_size
}

// ---- icons ----------------------------------------------------------------

fn icon_bytes(name: &str) -> &'static [u8] {
    match name {
        "claude" => ICON_CLAUDE,
        "codex" => ICON_CODEX,
        "agy" => ICON_AGY,
        other => panic!("unknown embedded icon {other:?}"),
    }
}

type IconCache = Mutex<HashMap<(String, i32), Arc<Image>>>;
type FadedIconCache = Mutex<HashMap<(String, i32, u64), Arc<Image>>>;

fn icon_image(name: &str, size: i32) -> Arc<Image> {
    static CACHE: OnceLock<IconCache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(im) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(name.to_string(), size))
    {
        return im.clone();
    }
    let src = Image::from_png_bytes(icon_bytes(name))
        .unwrap_or_else(|e| panic!("embedded icon {name}: {e}"));
    let im = Arc::new(src.resize(size, size, Filter::Lanczos));
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() >= 64 {
        c.clear();
    }
    c.insert((name.to_string(), size), im.clone());
    im
}

fn faded_icon(name: &str, size: i32, alpha: f64) -> Arc<Image> {
    static CACHE: OnceLock<FadedIconCache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (name.to_string(), size, alpha.to_bits());
    if let Some(im) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return im.clone();
    }
    let mut im = (*icon_image(name, size)).clone();
    for p in im.data.as_chunks_mut::<4>().0 {
        p[3] = (p[3] as f64 * alpha) as u8;
    }
    let im = Arc::new(im);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() >= 256 {
        c.clear();
    }
    c.insert(key, im.clone());
    im
}

// ---- numbers and text -------------------------------------------------------

/// Nearest pixel, halves up: the one rounding rule for shape coordinates.
#[inline]
pub fn px(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

/// Python round(): halves to even.
#[inline]
pub fn pyround(v: f64) -> f64 {
    v.round_ties_even()
}

/// Mix color a toward b by fraction k.
pub fn blend(a: Rgb, b: Rgb, k: f64) -> Rgb {
    let m = |x: u8, y: u8| pyround(x as f64 + (y as f64 - x as f64) * k) as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// A value capped to a digit budget and space-padded, so neighbours never shift.
pub fn capped(v: f64, digits: u32) -> String {
    let digits = digits.min(15);
    let top = 10f64.powi(digits as i32) - 1.0;
    let n = pyround(v).max(0.0).min(top) as i64;
    format!("{n:>width$}", width = digits as usize)
}

/// Percent label capped at 99 so it never needs a third digit.
pub fn pct_text(v: f64) -> String {
    capped(v, 2) + "%"
}

pub fn temp_text(v: f64, unit: &str) -> String {
    capped(v, 2) + unit
}

pub fn watts_text(v: f64, digits: u32) -> String {
    capped(v, digits) + "W"
}

/// Python's f"{v:.0f}": round half to even on the exact binary value, as Rust's format does.
pub fn f0(v: f64) -> String {
    format!("{v:.0}")
}

/// At most 3 significant digits and 5 chars: 3.4M, 18.5K, 185K, 123M, 870.
pub fn human_count(n: f64) -> String {
    let units = [("B", 1e9), ("M", 1e6), ("K", 1e3)];
    for (i, (unit, size)) in units.iter().enumerate() {
        if n >= *size {
            let v = n / size;
            let s = if v < 99.95 {
                format!("{v:.1}")
            } else {
                format!("{v:.0}")
            };
            if s == "1000" && i > 0 {
                // 999.6K rounds up: promote to the next unit
                return format!("1.0{}", units[i - 1].0);
            }
            return s + unit;
        }
    }
    if n < 999.5 {
        format!("{n:.0}")
    } else {
        "1.0K".into()
    }
}

/// 1536 -> '1.5K'. min_unit "K" keeps small values in K ('0.2K') instead of bytes.
pub fn human_bytes(n: f64, suffix: &str, min_unit: &str) -> String {
    let units = ["B", "K", "M", "G", "T"];
    let min = units.iter().position(|u| *u == min_unit).unwrap_or(0);
    let mut n = n;
    for (i, unit) in units.iter().enumerate() {
        if (n.abs() < 1024.0 && i >= min) || *unit == "T" {
            return if *unit == "B" {
                format!("{n:.0}{unit}{suffix}")
            } else {
                format!("{n:.1}{unit}{suffix}")
            };
        }
        n /= 1024.0;
    }
    format!("{n:.1}T{suffix}")
}

/// Compact age: '45s', '12m', '3h', '2d'.
pub fn duration_text(seconds: f64) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    for (unit, size) in [("d", 86400.0), ("h", 3600.0), ("m", 60.0)] {
        if seconds >= size {
            return format!("{}{unit}", (seconds / size).floor() as i64);
        }
    }
    format!("{}s", seconds as i64)
}

/// A single private-use character: a Nerd Font icon rather than a word.
pub fn is_glyph(label: &str) -> bool {
    let mut it = label.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => (0xE000..=0xF8FF).contains(&(c as u32)) || c as u32 >= 0xF0000,
        _ => false,
    }
}

/// Rolling mean over the last n samples, so readouts don't jitter every refresh.
#[derive(Clone, Debug)]
pub struct Rolling {
    values: VecDeque<f64>,
    n: usize,
}

impl Rolling {
    pub fn new(n: usize) -> Rolling {
        Rolling {
            values: VecDeque::new(),
            n: n.max(1),
        }
    }

    pub fn add(&mut self, v: f64) -> f64 {
        if self.values.len() == self.n {
            self.values.pop_front();
        }
        self.values.push_back(v);
        self.current()
    }

    /// The mean without adding a new sample, for a tick with no fresh reading.
    pub fn current(&self) -> f64 {
        if self.values.is_empty() {
            0.0
        } else {
            self.values.iter().sum::<f64>() / self.values.len() as f64
        }
    }
}

/// Window size in samples for a widget's `smooth` option (seconds; 0 disables).
pub fn smooth_samples(seconds: f64, interval: f64) -> usize {
    (pyround(seconds / interval) as i64).max(1) as usize
}

/// Ink tops for groups of items (their ink heights) stacked from `top` to `bottom` (see
/// the Python theme.spread).
pub fn spread(
    top: f64,
    bottom: f64,
    groups: &[Vec<f64>],
    within: Option<f64>,
    ratio: f64,
    max_within: Option<f64>,
) -> Vec<Vec<i64>> {
    if groups.is_empty() {
        return Vec::new();
    }
    let heights: f64 = groups.iter().flatten().sum();
    let n_in: usize = groups.iter().map(|g| g.len().saturating_sub(1)).sum();
    let n_between = groups.len() - 1;
    let spare = bottom - top - heights;
    let (mut inside, mut between);
    if n_between == 0 {
        inside = if n_in > 0 { spare / n_in as f64 } else { 0.0 };
        between = 0.0;
    } else if let Some(w) = within {
        inside = w;
        between = (spare - n_in as f64 * inside) / n_between as f64;
    } else {
        let denom = n_in as f64 + ratio * n_between as f64;
        inside = if denom > 0.0 { spare / denom } else { 0.0 };
        if let Some(m) = max_within
            && inside > m {
                inside = m;
            }
        between = (spare - n_in as f64 * inside) / n_between as f64;
    }
    inside = inside.floor().max(0.0);
    between = between.floor().max(0.0);
    let used = heights + n_in as f64 * inside + n_between as f64 * between;
    let mut y = top + ((bottom - top - used) / 2.0).floor().max(0.0);
    let mut out = Vec::new();
    for g in groups {
        let mut tops = Vec::new();
        for (i, hh) in g.iter().enumerate() {
            tops.push(y as i64);
            y += hh + if i < g.len() - 1 { inside } else { 0.0 };
        }
        out.push(tops);
        y += between;
    }
    out
}

pub const TITLE: f64 = 20.0;
pub const BODY: f64 = 20.0;
pub const RADIUS: f64 = 4.0;
pub const BAR_RADIUS: i32 = 3;
pub const ICON_BOX: f64 = 26.0;
pub const ONE_SQUEEZE: f64 = 0.62;
pub const STALE: &str = "\u{F0955}";

/// (top, bottom) of text's ink relative to its drawing origin; digits by default.
pub fn ink(f: &Font, text: &str) -> (f64, f64) {
    let (_, y0, _, y1) = f.bbox(text);
    (y0, y1)
}

/// Vertical centre of the digits of a stat_line drawn at y.
pub fn headline_centre(y: f64, size: f64) -> f64 {
    let (y0, y1) = ink(&bold(size), "0");
    ((y + y0) + (y + y1)) / 2.0
}

/// y to draw a stat_line at: its digits' ink top on the card's top margin (6 without one).
pub fn headline_y(t: &Theme, size: f64) -> f64 {
    if t.margin.is_none() {
        return 6.0;
    }
    let (y0, _) = ink(&bold(size), "0");
    px(t.pad as f64 - y0) as f64
}

/// Largest font <= size whose rendering of text fits max_width (shrink-to-fit).
pub fn fit_font(text: &str, size: f64, max_width: f64, weight: &str) -> Arc<Font> {
    let mut size = size;
    while size > 8.0 && font(size, weight).length(text) > max_width {
        size -= 2.0;
    }
    font(size, weight)
}

/// Truncate with an ellipsis so text fits in width pixels.
pub fn fit_text(text: &str, f: &Font, width: f64) -> String {
    if text.is_empty() || width <= 0.0 {
        return String::new();
    }
    if f.length(text) <= width {
        return text.to_string();
    }
    let mut s = text.to_string();
    while !s.is_empty() && f.length(&(s.clone() + "…")) > width {
        s.pop();
    }
    s + "…"
}

fn snap_box(x: f64, y: f64, w: f64, h: f64) -> (i32, i32, i32, i32) {
    let (x0, y0) = (px(x), px(y));
    (x0, y0, px(x + w) - x0, px(y + h) - y0)
}

/// A widget's drawing surface: its image, plus the theme for this frame.
pub struct D<'a> {
    pub im: &'a mut Image,
    pub t: Theme,
    /// Inside a shared [[card]]: card() skips its background.
    pub frameless: bool,
}

impl D<'_> {
    #[cfg(test)]
    pub(crate) fn on(im: &mut Image, frameless: bool) -> D<'_> {
        D {
            im,
            t: current(),
            frameless,
        }
    }

    /// A theme color by role name; layouts are validated, so an unknown one is a bug.
    pub fn role(&self, name: &str) -> Rgb {
        self.t.role(name).unwrap_or_else(|e| panic!("{e}"))
    }

    // ---- ImageDraw, with theme.Draw's px() snapping for shapes ----

    pub fn text(&mut self, x: f64, y: f64, s: &str, f: &Font, fill: Rgb) {
        let (ix, iy) = (x.trunc(), y.trunc());
        let start = ((x - ix) as f32, (y - iy) as f32);
        let (mask, (ox, oy)) = f.render(s, start);
        self.im
            .fill_masked(&fill, ix as i32 + ox, iy as i32 + oy, &mask);
    }

    pub fn text_right(&mut self, right: f64, y: f64, s: &str, f: &Font, fill: Rgb) {
        self.text(right - f.length(s), y, s, f, fill);
    }

    pub fn rectangle(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, fill: Rgb) {
        let (x0, y0, x1, y1) = (px(x0), px(y0), px(x1), px(y1));
        if x1 < x0 || y1 < y0 {
            return; // Pillow raises; the Python widget's draw would stop here
        }
        draw::rectangle(self.im, x0, y0, x1, y1, &fill, true, 0);
    }

    pub fn rounded_rectangle(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        radius: f64,
        fill: Rgb,
    ) {
        let b = (px(x0) as f64, px(y0) as f64, px(x1) as f64, px(y1) as f64);
        draw::rounded_rectangle(self.im, b, radius, &fill);
    }

    pub fn line(&mut self, pts: &[(f64, f64)], fill: Rgb, width: i32) {
        let snapped: Vec<(f64, f64)> = pts
            .iter()
            .map(|&(x, y)| (px(x) as f64, px(y) as f64))
            .collect();
        draw::polyline(self.im, &snapped, &fill, width, false);
    }

    pub fn ellipse(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, fill: Rgb) {
        draw::ellipse(self.im, px(x0), px(y0), px(x1), px(y1), &fill, true, 1);
    }

    pub fn polygon(&mut self, pts: &[(f64, f64)], fill: Rgb) {
        let snapped: Vec<(i32, i32)> = pts.iter().map(|&(x, y)| (px(x), px(y))).collect();
        draw::polygon_fill(self.im, &snapped, &fill);
    }

    // ---- theme helpers ----

    pub fn card_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let c = self.t.card;
        self.rounded_rectangle(x + 2.0, y + 2.0, x + w - 3.0, y + h - 3.0, RADIUS, c);
    }

    /// Draw the card background; returns the y where content should start.
    pub fn card(&mut self, w: i32, h: i32, title: Option<&str>) -> f64 {
        if !self.frameless {
            self.card_rect(0.0, 0.0, w as f64, h as f64);
        }
        if let Some(title) = title.filter(|s| !s.is_empty()) {
            let m = self.t.muted;
            self.text(self.t.pad as f64, 10.0, title, &bold(TITLE), m);
            return 36.0;
        }
        10.0
    }

    /// Paste turzx/assets/<name>.png, alpha-blended; `alpha` < 1 fades it.
    pub fn icon(&mut self, x: f64, y: f64, name: &str, size: i32, alpha: f64) {
        let im = if alpha >= 1.0 {
            icon_image(name, size)
        } else {
            faded_icon(name, size, pyround(alpha.max(0.0) * 100.0) / 100.0)
        };
        self.im.paste_masked(&im, px(x), px(y), &im);
    }

    /// Bar whose fill is exact to the pixel, quantized to `step` percent. Its edges are
    /// snapped (not x and w apart), so a bar ends on the pixel its right edge rounds to.
    #[allow(clippy::too_many_arguments)]
    pub fn bar(&mut self, x: f64, y: f64, w: f64, h: f64, pct: f64, color: Option<Rgb>, step: f64) {
        let (x, y, w, h) = snap_box(x, y, w, h);
        if w <= 0 || h <= 0 {
            return;
        }
        let step = if step.is_finite() && step > 0.0 { step } else { 1.0 };
        let pct = (pyround(pct / step) * step).clamp(0.0, 100.0);
        let r = BAR_RADIUS.min(h / 2);
        let track = self.t.track;
        self.rounded_rectangle(
            x as f64,
            y as f64,
            (x + w - 1) as f64,
            (y + h - 1) as f64,
            r as f64,
            track,
        );
        let fill_w = px(w as f64 * pct / 100.0);
        if fill_w <= 0 {
            return;
        }
        // clip the fill to the bar outline so small values keep their true width
        let mut mask = Image::gray(w, h, 0);
        draw::rounded_rectangle(
            &mut mask,
            (0.0, 0.0, (w - 1) as f64, (h - 1) as f64),
            r as f64,
            &[255],
        );
        mask.fill_rect(&[0], fill_w, 0, w, h);
        let c = color.unwrap_or_else(|| self.t.level_color(pct));
        self.im.fill_masked(&c, x, y, &mask);
    }

    /// Vertical bar filling bottom-up, exact to the pixel, quantized to `step` percent.
    #[allow(clippy::too_many_arguments)]
    pub fn vbar(&mut self, x: f64, y: f64, w: f64, h: f64, pct: f64, color: Rgb, step: f64) {
        let (x, y, w, h) = snap_box(x, y, w, h);
        if w <= 0 || h <= 0 {
            return;
        }
        let step = if step.is_finite() && step > 0.0 { step } else { 1.0 };
        let pct = (pyround(pct / step) * step).clamp(0.0, 100.0);
        let r = BAR_RADIUS.min(w / 2);
        let track = self.t.track;
        self.rounded_rectangle(
            x as f64,
            y as f64,
            (x + w - 1) as f64,
            (y + h - 1) as f64,
            r as f64,
            track,
        );
        let fill_h = px(h as f64 * pct / 100.0);
        if fill_h <= 0 {
            return;
        }
        let mut mask = Image::gray(w, h, 0);
        draw::rounded_rectangle(
            &mut mask,
            (0.0, 0.0, (w - 1) as f64, (h - 1) as f64),
            r as f64,
            &[255],
        );
        mask.fill_rect(&[0], 0, 0, w, h - fill_h);
        self.im.fill_masked(&color, x, y, &mask);
    }

    /// Area graph. dim draws it faint, for use as a background behind text.
    #[allow(clippy::too_many_arguments)]
    pub fn sparkline(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        values: &[f64],
        vmax: f64,
        color: Option<Rgb>,
        dim: bool,
    ) {
        let color = color.unwrap_or(self.t.accent);
        if values.len() < 2 {
            return;
        }
        let (x, y, w, h) = snap_box(x, y, w, h);
        if w <= 0 || h < 2 {
            return;
        }
        let vmax = vmax
            .max(values.iter().cloned().fold(f64::MIN, f64::max))
            .max(1e-9);
        let line = blend(self.t.card, color, if dim { 0.5 } else { 1.0 });
        let fill = blend(self.t.card, color, if dim { 0.15 } else { 0.33 });
        // no anti-aliased lines/polygons: draw at SS× over the existing pixels, then box-downsample
        const SS: i32 = 4;
        let mut layer = self.im.crop(x, y - 2, x + w, y + h + 2).upscale(SS);
        let step = (w * SS) as f64 / (values.len() - 1) as f64;
        let base = ((h + 2) * SS) as f64;
        let half = SS as f64; // half the 2 px line: keep the whole line inside the graph
        let pts: Vec<(f64, f64)> = values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                (
                    i as f64 * step,
                    base - half - (v / vmax) * ((h * SS) as f64 - 2.0 * half),
                )
            })
            .collect();
        let mut poly: Vec<(i32, i32)> = vec![(0, base as i32)];
        poly.extend(pts.iter().map(|&(px_, py)| (px_ as i32, py as i32)));
        poly.push((w * SS, base as i32));
        draw::polygon_fill(&mut layer, &poly, &fill);
        draw::polyline(&mut layer, &pts, &line, 2 * SS, true);
        let small = layer.resize(w, h + 4, Filter::Box);
        self.im.paste(&small, x, y - 2);
    }

    /// Annulus gauge filled clockwise from 12 o'clock (anti-aliased by supersampling).
    /// pct None draws only the track (no data).
    pub fn ring(&mut self, cx: f64, cy: f64, r: f64, width: f64, pct: Option<f64>, color: Rgb) {
        const SS: i32 = 4;
        let b = (
            px(cx - r - 1.0),
            px(cy - r - 1.0),
            px(cx + r + 1.0),
            px(cy + r + 1.0),
        );
        let size = (b.2 - b.0, b.3 - b.1);
        if size.0 <= 0 || size.1 <= 0 {
            return;
        }
        let mut layer = self.im.crop(b.0, b.1, b.2, b.3).upscale(SS);
        let o = SS;
        let (x1, y1) = (layer.w - o - 1, layer.h - o - 1);
        let wpx = px(width * SS as f64);
        let track = self.t.track;
        draw::arc(&mut layer, o, o, x1, y1, 0.0, 360.0, &track, wpx);
        if let Some(p) = pct.filter(|p| p.is_finite() && *p != 0.0) {
            let end = -90.0 + 360.0 * p.clamp(0.0, 100.0) / 100.0;
            draw::arc(&mut layer, o, o, x1, y1, -90.0, end as f32, &color, wpx);
        }
        let small = layer.resize(size.0, size.1, Filter::Box);
        self.im.paste(&small, b.0, b.1);
    }

    /// Draw [(text, color), ...] right-aligned as one line, each field in its own color.
    pub fn fields_right(
        &mut self,
        right: f64,
        y: f64,
        fields: &[(String, Rgb)],
        f: &Font,
        gap: &str,
    ) {
        let mut right = right;
        for (text, color) in fields.iter().rev() {
            self.text_right(right, y, text, f, *color);
            right -= f.length(&format!("{text}{gap}"));
        }
    }

    /// An icon glyph scaled so its ink's longest side is `box_` px, vertically centred on
    /// cy and starting at x (or centred on x).
    pub fn glyph_icon(
        &mut self,
        x: f64,
        cy: f64,
        glyph: &str,
        box_: f64,
        fill: Option<Rgb>,
        centre_x: bool,
    ) {
        let (x0, y0, x1, y1) = regular(100.0).bbox(glyph);
        let f = regular(px(100.0 * box_ / (x1 - x0).max(y1 - y0).max(1.0)).max(6) as f64);
        let (x0, y0, x1, y1) = f.bbox(glyph);
        let left = if centre_x {
            x - (x0 + x1) / 2.0
        } else {
            x - x0
        };
        let c = fill.unwrap_or(self.t.muted);
        self.text(left, cy - (y0 + y1) / 2.0, glyph, &f, c);
    }

    /// Card headline: label on the left, fixed-width colored readings right-aligned.
    pub fn stat_line(
        &mut self,
        w: f64,
        y: f64,
        label: &str,
        fields: &[(String, Rgb)],
        size: f64,
        gap: &str,
    ) {
        let f = bold(size);
        let pad = self.t.pad as f64;
        if is_glyph(label) {
            self.glyph_icon(pad, headline_centre(y, size), label, ICON_BOX, None, false);
        } else {
            let m = self.t.muted;
            self.text(pad, y, label, &f, m);
        }
        self.fields_right(w - pad, y, fields, &f, gap);
    }

    /// A memory bar in line with the headline, then the full-width history graph under it.
    #[allow(clippy::too_many_arguments)]
    pub fn graph_with_bar(
        &mut self,
        w: f64,
        h: f64,
        size: f64,
        history: &[f64],
        color: Rgb,
        pct: f64,
        bar_color: Rgb,
        fields: &[(String, Rgb)],
        y: f64,
        gap: &str,
    ) {
        let f = bold(size);
        let (_, digits) = ink(&f, "0");
        let digits = digits + y;
        let joined: Vec<&str> = fields.iter().map(|(t, _)| t.as_str()).collect();
        let readings = f.length(&joined.join(gap));
        let pad = self.t.pad as f64;
        let left = pad + ICON_BOX + 10.0;
        self.bar(
            left,
            px(headline_centre(y, size) - 7.0) as f64,
            w - pad - readings - 14.0 - left,
            14.0,
            pct,
            Some(bar_color),
            1.0,
        );
        let (top, bottom) = if self.t.margin.is_none() {
            (px(digits) as f64 + 4.0, h - 10.0)
        } else {
            (px(digits) as f64 + 6.0, h - pad)
        };
        self.sparkline(
            pad,
            top,
            w - 2.0 * pad,
            bottom - top,
            history,
            100.0,
            Some(color),
            true,
        );
    }

    /// Bottom row of a card: bar with "used/total" right of it, or "used/total" above a
    /// full-width bar when that would leave the bar under half the card.
    #[allow(clippy::too_many_arguments)]
    pub fn usage_bar(
        &mut self,
        w: f64,
        h: f64,
        pct: f64,
        used: f64,
        total: f64,
        color: Rgb,
        numbers: bool,
    ) {
        let pad = self.t.pad as f64;
        if !numbers {
            self.bar(pad, h - 24.0, w - 2.0 * pad, 14.0, pct, Some(color), 1.0);
            return;
        }
        let f = bold(18.0);
        let total_s = human_bytes(total, "", "B");
        let label = format!("{}/{}", human_bytes(used, "", "B"), total_s);
        let widest = f.length(&format!("999.9M/{total_s}"));
        let text = self.t.text;
        if w - 2.0 * pad - widest - 10.0 >= (w - 2.0 * pad) / 2.0 {
            self.text_right(w - pad, h - 28.0, &label, &f, text);
            self.bar(
                pad,
                h - 24.0,
                w - 2.0 * pad - widest - 10.0,
                14.0,
                pct,
                Some(color),
                1.0,
            );
        } else {
            self.text_right(w - pad, h - 50.0, &label, &f, text);
            self.bar(pad, h - 24.0, w - 2.0 * pad, 14.0, pct, Some(color), 1.0);
        }
    }

    /// Right-aligned clock time whose leading "1" (10-12 o'clock) is drawn condensed.
    pub fn time_right(&mut self, right: f64, y: f64, text: &str, f: &Font, fill: Rgb) {
        if !(text.chars().count() == 5 && text.starts_with('1')) {
            self.text_right(right, y, text, f, fill);
            return;
        }
        let rest = &text[1..];
        let rest_w = f.length(rest);
        self.text(right - rest_w, y, rest, f, fill);
        let adv = f.length("1");
        let mut glyph = Image::rgba(
            adv.ceil() as i32,
            (f.size as f64 * 1.3).ceil() as i32,
            [0, 0, 0, 0],
        );
        {
            let gd = D {
                im: &mut glyph,
                t: self.t.clone(),
                frameless: true,
            };
            let (mask, (ox, oy)) = f.render("1", (0.0, 0.0));
            gd.im
                .fill_masked(&[fill[0], fill[1], fill[2], 255], ox, oy, &mask);
        }
        let glyph = glyph.resize(px(glyph.w as f64 * ONE_SQUEEZE), glyph.h, Filter::Lanczos);
        self.im.paste_masked(
            &glyph,
            px(right - rest_w - glyph.w as f64 - 2.0),
            px(y),
            &glyph,
        );
    }

    /// Small yellow clock-alert glyph used instead of 'updated Xm ago' text.
    pub fn stale_mark(&mut self, x: f64, y: f64, size: f64) {
        let c = self.t.yellow;
        self.text(x, y, STALE, &regular(size), c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_and_unit_formatters_preserve_digit_caps_and_unit_promotions() {
        assert_eq!(capped(99.6, 2), "99");
        assert_eq!(capped(-4.0, 2), " 0");
        assert_eq!(capped(1e30, 50), "999999999999999");
        assert_eq!(capped(f64::NAN, 2), " 0");
        assert_eq!(pct_text(100.0), "99%");
        assert_eq!(human_count(999.4), "999");
        assert_eq!(human_count(999.6), "1.0K");
        assert_eq!(human_count(999_600.0), "1.0M");
        assert_eq!(human_bytes(0.0, "/s", "K"), "0.0K/s");
        assert_eq!(human_bytes(1536.0, "", "B"), "1.5K");
        assert_eq!(duration_text(-5.0), "0s");
        assert_eq!(duration_text(45.0), "45s");
        assert_eq!(duration_text(3600.0), "1h");
        assert_eq!(duration_text(172_800.0), "2d");
        assert!(!is_glyph("ab"));
        assert!(is_glyph("\u{F015}"));
    }

    #[test]
    fn rolling_and_spread_layout_math() {
        let mut r = Rolling::new(2);
        assert_eq!(r.current(), 0.0);
        assert_eq!(r.add(10.0), 10.0);
        assert_eq!(r.add(20.0), 15.0);
        assert_eq!(r.add(30.0), 25.0);

        assert!(spread(0.0, 100.0, &[], None, 0.5, None).is_empty());
        let rows = spread(0.0, 100.0, &[vec![10.0, 10.0], vec![10.0]], None, 0.5, None);
        assert_eq!(rows.len(), 2);
        assert!(rows[0][0] < rows[0][1] && rows[0][1] < rows[1][0]);
        let tight = spread(0.0, 20.0, &[vec![15.0], vec![15.0]], None, 0.5, None);
        assert_eq!(tight[0][0], 0);
        assert_eq!(tight[1][0], 15);
        let zero_ratio = spread(0.0, 50.0, &[vec![10.0], vec![10.0]], None, 0.0, None);
        assert_eq!(zero_ratio[0][0], 0);
        assert_eq!(zero_ratio[1][0], 40);
        let f = regular(14.0);
        assert_eq!(fit_text("", &f, -5.0), "");
        assert_eq!(fit_text("abc", &f, -5.0), "");
    }

    #[test]
    fn theme_loader_applies_muted_lift_and_resets_omitted_keys_to_defaults() {
        let _g = TEST_FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved = current();
        let full = load_from_str(
            r##"
            accent = "#010203"
            dark_foreground = "#202020"
            bright_foreground = "#E0E0E0"
            "##,
            Some(0.5),
        )
        .unwrap();
        assert_eq!(full.accent, [1, 2, 3]);
        assert_eq!(full.muted, blend([0x20, 0x20, 0x20], [0xE0, 0xE0, 0xE0], 0.5));
        *THEME.write().unwrap_or_else(|e| e.into_inner()) = full;

        let reset = load_from_str(r##"green = "#112233""##, Some(0.0)).unwrap();
        assert_eq!(reset.accent, DEFAULT.accent);
        assert_eq!(reset.green, [0x11, 0x22, 0x33]);
        assert!(load_from_str(r##"accent = "nothex""##, None).is_err());
        assert!(load_from_str("", Some(1.5)).is_err());

        *THEME.write().unwrap_or_else(|e| e.into_inner()) = saved;
    }

    #[test]
    fn drawing_primitives_bar_vbar_sparkline_ring_and_time_right() {
        let _g = TEST_FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut im = Image::rgb(260, 120, [0, 0, 0]);
        let mut d = D::on(&mut im, false);
        d.bar(10.0, 10.0, 100.0, 10.0, 0.0, None, 1.0);
        d.bar(10.0, 26.0, 100.0, 10.0, 1.0, None, 1.0);
        d.bar(10.0, 42.0, 100.0, 10.0, 100.0, None, 1.0);
        let (accent, green) = (d.t.accent, d.t.green);
        d.vbar(120.0, 10.0, 10.0, 50.0, 50.0, accent, 1.0);
        d.sparkline(10.0, 60.0, 100.0, 30.0, &[10.0, 50.0, 25.0, 80.0], 100.0, Some(accent), true);
        d.ring(150.0, 30.0, 12.0, 3.0, Some(75.0), green);
        let f = regular(24.0);
        let fill = d.t.text;
        d.time_right(250.0, 70.0, "10:08", &f, fill);
        d.time_right(250.0, 95.0, "9:08", &f, fill);
        // 1% fill at x=10 must differ from 0% track at x=10 (exact narrow fill rendered)
        let row0 = &im.data[im.idx(10, 15)..im.idx(10, 15) + 3];
        let row1 = &im.data[im.idx(10, 31)..im.idx(10, 31) + 3];
        assert_ne!(row0, row1);
    }
}
