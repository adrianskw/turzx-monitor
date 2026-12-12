//! Current conditions and the hourly forecast from Open-Meteo (no API key needed), shared
//! by the weather, forecast and clock_weather widgets.

use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::{NaiveDateTime, TimeDelta};

use crate::theme::{self, D, bold, f0, px, regular, size_of};
use crate::util::{mono, now, strftime};
use crate::widget::{Opts, Widget, interval};

/// WMO weather code -> (Nerd Font Material Design icon, description)
fn code_icon(code: i64) -> &'static str {
    match code {
        0 => "\u{F0599}",
        1 | 2 => "\u{F0595}",
        3 => "\u{F0590}",
        45 | 48 => "\u{F0591}",
        51 | 53 | 55 | 61 | 63 | 80 => "\u{F0597}",
        65 | 81 | 82 => "\u{F0596}",
        66 | 67 => "\u{F067F}",
        71 | 73 | 77 | 85 | 86 => "\u{F0598}",
        75 => "\u{F0F36}",
        95 | 96 | 99 => "\u{F0593}",
        _ => "\u{F0590}",
    }
}

const NIGHT_CLEAR: &str = "\u{F0594}";
const NIGHT_PARTLY_CLOUDY: &str = "\u{F0F31}";
pub(crate) const HUMIDITY: &str = "\u{F058E}";
const HOURS: usize = 5; // hourly forecast columns shown by the weather widget
const FORECAST_HOURS: usize = 24; // fetched, so layouts can show more
const CACHE_SECONDS: f64 = 60.0;
const CACHE_CAP: usize = 16;

pub fn glyph(code: i64, is_day: i64) -> &'static str {
    if is_day == 0 && code == 0 {
        return NIGHT_CLEAR;
    }
    if is_day == 0 && (code == 1 || code == 2) {
        return NIGHT_PARTLY_CLOUDY;
    }
    code_icon(code)
}

#[derive(Clone, Debug)]
pub struct Hour {
    pub when: NaiveDateTime,
    pub code: i64,
    pub is_day: i64,
    pub temp: f64,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub temperature: f64,
    pub humidity: f64,
    pub code: i64,
    pub is_day: i64,
    pub high: f64,
    pub low: f64,
    pub hours: Vec<Hour>,
    pub fetched_at: f64,
}

/// A validated location, or None when no location was supplied.
pub fn coordinates(opts: &Opts) -> Result<Option<(f64, f64)>, String> {
    match (opts.get("latitude"), opts.get("longitude")) {
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => {}
        _ => return Err("latitude and longitude must be set together".into()),
    }
    let err = || "latitude and longitude must be numbers".to_string();
    if opts.get("latitude").is_some_and(|v| v.is_bool())
        || opts.get("longitude").is_some_and(|v| v.is_bool())
    {
        return Err(err());
    }
    let lat = opts.try_num("latitude", 0.0).map_err(|_| err())?;
    let lon = opts.try_num("longitude", 0.0).map_err(|_| err())?;
    if !lat.is_finite()
        || !lon.is_finite()
        || !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lon)
    {
        return Err("latitude must be -90 to 90 and longitude -180 to 180".into());
    }
    Ok(Some((lat, lon)))
}

type Cache = Mutex<HashMap<String, (f64, Arc<Snapshot>)>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn fetch_lock(url: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap();
    if !locks.contains_key(url) && locks.len() >= CACHE_CAP {
        locks.retain(|_, v| Arc::strong_count(v) > 1);
    }
    locks.entry(url.to_string()).or_default().clone()
}

#[derive(Default)]
struct State {
    snapshot: Option<Arc<Snapshot>>,
    error: Option<String>,
    preview_now: Option<f64>,
}

/// The data side of the weather widgets: one location's conditions, refreshed by update().
pub struct WeatherSource {
    pub location: Option<(f64, f64)>,
    imperial: bool,
    pub interval: f64,
    state: Mutex<State>,
}

impl WeatherSource {
    pub fn new(opts: &Opts, default_interval: f64) -> Result<WeatherSource, String> {
        let location = coordinates(opts)?;
        let error = location
            .is_none()
            .then(|| "set TURZX_LATITUDE and TURZX_LONGITUDE".to_string());
        Ok(WeatherSource {
            location,
            imperial: opts.is("units", "imperial"),
            interval: interval(opts, default_interval)?,
            state: Mutex::new(State {
                error,
                ..Default::default()
            }),
        })
    }

    pub fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.state.lock().unwrap().snapshot.clone()
    }

    pub fn error(&self) -> Option<String> {
        self.state.lock().unwrap().error.clone()
    }

    pub fn freshness_text(&self, snap: &Snapshot) -> Option<String> {
        let st = self.state.lock().unwrap();
        let now = st.preview_now.unwrap_or_else(now);
        let age = (now - snap.fetched_at).max(0.0);
        if st.error.is_some() || age >= 2.0 * self.interval {
            return Some(format!("updated {} ago", theme::duration_text(age)));
        }
        None
    }

    pub fn next_delay(&self) -> f64 {
        if self.error().is_some() && self.location.is_some() {
            60.0
        } else {
            self.interval
        }
    }

    pub fn update(&self) {
        let Some((lat, lon)) = self.location else {
            return;
        };
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
             &current=temperature_2m,relative_humidity_2m,weather_code,is_day\
             &daily=temperature_2m_max,temperature_2m_min&forecast_days=2&timezone=auto\
             &hourly=temperature_2m,weather_code,is_day&forecast_hours={}{}",
            FORECAST_HOURS + 1,
            if self.imperial {
                "&temperature_unit=fahrenheit"
            } else {
                ""
            }
        );
        // only one widget per location fetches; waiters recheck the cache after it finishes
        let lock = fetch_lock(&url);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let hit = cache().lock().unwrap().get(&url).cloned();
        let now_mono = mono();
        if let Some((at, snap)) = hit
            && now_mono - at < CACHE_SECONDS
        {
            let mut st = self.state.lock().unwrap();
            st.snapshot = Some(snap);
            st.error = None;
            return;
        }
        match fetch(&url) {
            Ok(snap) => {
                let snap = Arc::new(snap);
                {
                    let mut c = cache().lock().unwrap();
                    let t = mono();
                    if !c.contains_key(&url) && c.len() >= CACHE_CAP {
                        c.retain(|_, (at, _)| t - *at < CACHE_SECONDS);
                        if c.len() >= CACHE_CAP
                            && let Some(oldest) = c
                                .iter()
                                .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
                                .map(|(k, _)| k.clone())
                        {
                            c.remove(&oldest);
                        }
                    }
                    c.insert(url, (t, snap.clone()));
                }
                let mut st = self.state.lock().unwrap();
                st.snapshot = Some(snap);
                st.error = None;
            }
            Err(kind) => self.state.lock().unwrap().error = Some(format!("weather: {kind}")),
        }
    }

    pub fn set_sample(&self) {
        let imperial = self.imperial;
        let readings: [f64; 12] = if imperial {
            [72., 74., 76., 75., 73., 71., 70., 68., 66., 65., 64., 63.]
        } else {
            [22., 23., 24., 24., 23., 22., 21., 20., 19., 18., 18., 17.]
        };
        let codes = [0, 1, 2, 3, 2, 61, 61, 3, 2, 1, 0, 0];
        let start = crate::sample::date().with_minute0();
        let hours = (1..=12)
            .map(|i| Hour {
                when: start + TimeDelta::hours(i as i64),
                code: codes[i - 1],
                is_day: (i < 9) as i64,
                temp: readings[i - 1],
            })
            .collect();
        let snap = Snapshot {
            temperature: if imperial { 71.0 } else { 22.0 },
            humidity: 42.0,
            code: 0,
            is_day: 1,
            high: if imperial { 78.0 } else { 26.0 },
            low: if imperial { 63.0 } else { 17.0 },
            hours,
            fetched_at: crate::sample::now() - 60.0,
        };
        let mut st = self.state.lock().unwrap();
        st.snapshot = Some(Arc::new(snap));
        st.preview_now = Some(crate::sample::now());
        st.error = None;
    }
}

trait Minute0 {
    fn with_minute0(self) -> NaiveDateTime;
}

impl Minute0 for NaiveDateTime {
    fn with_minute0(self) -> NaiveDateTime {
        use chrono::Timelike;
        self.with_minute(0).unwrap()
    }
}

/// Error kinds named as Python's exceptions were, for the card's error line.
fn fetch(url: &str) -> Result<Snapshot, &'static str> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let mut resp = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(_) => "HTTPError",
        ureq::Error::Timeout(_) => "TimeoutError",
        _ => "URLError",
    })?;
    let body = resp.body_mut().read_to_string().map_err(|_| "URLError")?;
    let data: serde_json::Value = serde_json::from_str(&body).map_err(|_| "JSONDecodeError")?;
    parse(&data).ok_or("KeyError")
}

fn parse(data: &serde_json::Value) -> Option<Snapshot> {
    let current = data.get("current")?;
    let daily = data.get("daily")?;
    let hourly = data.get("hourly")?;
    let num = |v: &serde_json::Value| v.as_f64();
    let now_s = current.get("time")?.as_str()?;
    let times = hourly.get("time")?.as_array()?;
    let codes = hourly.get("weather_code")?.as_array()?;
    let is_days = hourly.get("is_day")?.as_array()?;
    let temps = hourly.get("temperature_2m")?.as_array()?;
    let mut hours = Vec::new();
    for (i, ts) in times.iter().enumerate() {
        let Some(ts) = ts.as_str() else { continue };
        if ts <= now_s {
            continue;
        }
        let hour = (|| -> Option<Hour> {
            Some(Hour {
                when: NaiveDateTime::parse_from_str(ts, "%Y-%m-%dT%H:%M").ok()?,
                code: codes.get(i).and_then(num)? as i64,
                is_day: is_days.get(i).and_then(num)? as i64,
                temp: temps.get(i).and_then(num)?,
            })
        })();
        if let Some(hr) = hour {
            hours.push(hr);
        }
    }
    hours.truncate(FORECAST_HOURS);
    Some(Snapshot {
        temperature: num(current.get("temperature_2m")?)?,
        humidity: num(current.get("relative_humidity_2m")?)?,
        code: num(current.get("weather_code")?)? as i64,
        is_day: num(current.get("is_day")?)? as i64,
        high: num(daily.get("temperature_2m_max")?.get(0)?)?,
        low: num(daily.get("temperature_2m_min")?.get(0)?)?,
        hours,
        fetched_at: now(),
    })
}

pub fn hour_label(when: &NaiveDateTime) -> String {
    strftime(when, "%-I%p").to_lowercase()
}

/// "" when any temperature needs a third character (100°+, -10°), else "°".
pub fn deg_for(hours: &[Hour]) -> &'static str {
    if hours.iter().any(|h| f0(h.temp).chars().count() > 2) {
        ""
    } else {
        "°"
    }
}

pub(crate) fn day_color(d: &D, is_day: i64) -> crate::img::Rgb {
    if is_day != 0 { d.t.orange } else { d.t.magenta }
}

// ---- weather ------------------------------------------------------------------

pub struct Weather {
    src: WeatherSource,
}

impl Weather {
    pub fn new(opts: Opts) -> Result<Weather, String> {
        Ok(Weather {
            src: WeatherSource::new(&opts, 600.0)?,
        })
    }
}

impl Widget for Weather {
    fn kind(&self) -> &'static str {
        "weather"
    }

    fn interval(&self) -> f64 {
        self.src.interval
    }

    fn next_delay(&self) -> f64 {
        self.src.next_delay()
    }

    fn update(&self) {
        self.src.update()
    }

    fn sample(&self) {
        self.src.set_sample()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, _h: i32) {
        d.card(w, _h, None);
        let pad = d.t.pad as f64;
        let w = w as f64;
        let Some(snap) = self.src.snapshot() else {
            let msg = self
                .src
                .error()
                .unwrap_or_else(|| "loading weather…".into());
            let m = d.t.muted;
            d.text(pad, 14.0, &msg, &regular(theme::BODY), m);
            return;
        };
        let (orange, text, muted, red, cyan, magenta) = (
            d.t.orange,
            d.t.text,
            d.t.muted,
            d.t.red,
            d.t.cyan,
            d.t.magenta,
        );
        // current conditions: icon + temp (right-aligned so 100°+ grows left), hi/lo + humidity
        d.text(
            pad,
            4.0,
            glyph(snap.code, snap.is_day),
            &regular(76.0),
            orange,
        );
        d.text_right(
            250.0,
            -8.0,
            &format!("{}°", f0(snap.temperature)),
            &bold(80.0),
            text,
        );
        let fb = bold(22.0);
        let fields = [
            (format!("↑{}°", f0(snap.high)), red),
            (format!("↓{}°", f0(snap.low)), cyan),
        ];
        d.fields_right(w - pad, 10.0, &fields, &fb, " ");
        d.text_right(
            w - pad,
            44.0,
            &format!("{HUMIDITY}{}", theme::pct_text(snap.humidity)),
            &regular(20.0),
            muted,
        );
        if let Some(age) = self.src.freshness_text(&snap) {
            d.text(pad, 74.0, &age, &regular(14.0), muted);
        }
        // hourly strip
        let hours = &snap.hours[..snap.hours.len().min(HOURS)];
        if hours.is_empty() {
            return;
        }
        let top = 92.0;
        let col = (w - 2.0 * pad) / hours.len() as f64;
        let (small, icon_f, temp_f) = (bold(16.0), regular(26.0), bold(21.0));
        for (i, hr) in hours.iter().enumerate() {
            let cx = pad + i as f64 * col + col / 2.0;
            let label = hour_label(&hr.when);
            d.text(cx - small.length(&label) / 2.0, top, &label, &small, muted);
            let temp_s = format!("{}°", f0(hr.temp));
            let row_w = 28.0 + temp_f.length(&temp_s);
            let x = cx - row_w / 2.0;
            let c = if hr.is_day != 0 { orange } else { magenta };
            d.text(x, top + 20.0, glyph(hr.code, hr.is_day), &icon_f, c);
            d.text(x + 28.0, top + 23.0, &temp_s, &temp_f, text);
        }
    }
}

// ---- forecast -----------------------------------------------------------------

/// Hourly forecast as a list that wraps into columns: "11am [icon] 72°" rows. Takes the
/// weather options plus `hours` (12) and `columns` (2).
pub struct Forecast {
    opts: Opts,
    src: WeatherSource,
    hours: usize,
    columns: usize,
}

impl Forecast {
    pub fn new(opts: Opts) -> Result<Forecast, String> {
        let src = WeatherSource::new(&opts, 600.0)?;
        let hours = opts.int("hours", 12);
        let columns = opts.int("columns", 2);
        if hours <= 0 || columns <= 0 {
            return Err("hours and columns must be positive".into());
        }
        Ok(Forecast {
            opts,
            src,
            hours: hours as usize,
            columns: columns as usize,
        })
    }

    /// y offset from a text origin to the middle of its ink (digits by default).
    fn half(f: &crate::text::Font, text: &str) -> f64 {
        let (_, y0, _, y1) = f.bbox(text);
        (y0 + y1) / 2.0
    }

    /// (label, temperature, icon) fonts: fixed sizes, or with `fill`, as large as the row
    /// height allows, shrunk until "12am [icon] 99°" fits the column width.
    fn fonts(&self, row_h: f64, col_w: f64, deg: &str) -> [Arc<crate::text::Font>; 3] {
        if !self.opts.truthy("fill", false) {
            return [bold(15.0), bold(18.0), regular(19.0)];
        }
        let mut size = row_h * 0.78;
        loop {
            let lf = bold(px(size * 0.78) as f64);
            let tf = bold(px(size) as f64);
            let gf = regular(px(size * 1.05) as f64);
            let need = lf.length("12am")
                + 8.0
                + gf.length("\u{F0F31}")
                + 12.0
                + tf.length(&if deg.is_empty() {
                    "107".to_string()
                } else {
                    format!("99{deg}")
                });
            if need <= col_w || size <= 12.0 {
                return [lf, tf, gf];
            }
            size -= 1.0;
        }
    }

    /// Current temperature (faint icon behind) and today's hi/lo/humidity, stacked above
    /// the hours. Returns the next free y.
    fn draw_now(&self, d: &mut D, w: f64, y: f64, snap: &Snapshot) -> f64 {
        let pad = d.t.pad as f64;
        let temp = format!("{}°", f0(snap.temperature));
        let tf = theme::fit_font(
            &temp,
            self.opts.int("now_size", 48) as f64,
            w - 2.0 * pad,
            "bold",
        );
        let (x0, y0, x1, y1) = tf.bbox(&temp);
        let (tx, ty) = (w - pad - tf.length(&temp), y - y0 + 2.0);
        let icon = glyph(snap.code, snap.is_day);
        let gf = regular(px(size_of(&tf) * 4.0 / 3.0) as f64);
        let (ix0, iy0, ix1, iy1) = gf.bbox(icon);
        let (cx, cy) = (tx + (x0 + x1) / 2.0, ty + (y0 + y1) / 2.0);
        let faint = theme::blend(d.t.card, d.t.orange, 0.25);
        d.text(
            cx - (ix0 + ix1) / 2.0,
            cy - (iy0 + iy1) / 2.0,
            icon,
            &gf,
            faint,
        );
        let text = d.t.text;
        d.text(tx, ty, &temp, &tf, text);
        if self.src.freshness_text(snap).is_some() {
            d.stale_mark(pad - 4.0, y, 18.0);
        }
        let y = ty + y1 + 8.0;
        let sf = bold(16.0);
        let fields = [
            (format!("↑{}°", f0(snap.high)), d.t.red),
            (format!("↓{}°", f0(snap.low)), d.t.cyan),
            (
                format!("{HUMIDITY}{}", theme::pct_text(snap.humidity)),
                d.t.muted,
            ),
        ];
        d.fields_right(w - pad, y, &fields, &sf, " ");
        y + 30.0
    }
}

impl Widget for Forecast {
    fn kind(&self) -> &'static str {
        "forecast"
    }

    fn interval(&self) -> f64 {
        self.src.interval
    }

    fn next_delay(&self) -> f64 {
        self.src.next_delay()
    }

    fn update(&self) {
        self.src.update()
    }

    fn sample(&self) {
        self.src.set_sample()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        let mut y = d.card(w, h, None);
        let pad = d.t.pad as f64;
        let (w, h) = (w as f64, h as f64);
        let Some(snap) = self.src.snapshot() else {
            let msg = self.src.error().unwrap_or_else(|| "loading…".into());
            let m = d.t.muted;
            d.text(pad, y, &msg, &regular(16.0), m);
            return;
        };
        let header = self.opts.truthy("now", false) || self.opts.truthy("summary", false);
        if self.opts.truthy("now", false) {
            y = self.draw_now(d, w, y, &snap);
        }
        if self.opts.truthy("summary", false) {
            // today's high / low / humidity as a header row
            let sf = bold(20.0);
            let fields = [
                (format!("↑{}°", f0(snap.high)), d.t.red),
                (format!("↓{}°", f0(snap.low)), d.t.cyan),
                (
                    format!("{HUMIDITY}{}", theme::pct_text(snap.humidity)),
                    d.t.muted,
                ),
            ];
            d.fields_right(w - pad, y - 2.0, &fields, &sf, " ");
            y += 30.0;
        }
        let hours = &snap.hours[..snap.hours.len().min(self.hours)];
        if hours.is_empty() {
            let m = d.t.muted;
            d.text(pad, y + 8.0, "forecast unavailable", &regular(16.0), m);
            return;
        }
        let per_col = hours.len().div_ceil(self.columns);
        let col_w = (w - 2.0 * pad) / self.columns as f64;
        let mut row_h = (h - y - 10.0) / per_col as f64;
        let deg = deg_for(hours);
        if d.t.margin.is_some() && !header {
            // rows from the top margin to the bottom one
            row_h = (h - 2.0 * pad) / per_col as f64;
        }
        let [lf, tf, gf] = self.fonts(row_h, col_w - 12.0 * (self.columns > 1) as i32 as f64, deg);
        let mut mids = None;
        if d.t.margin.is_some() && !header {
            // the temperatures' digits on the margins, whole-pixel gaps between rows
            let (d0, d1) = theme::ink(&tf, "0");
            let groups = vec![vec![d1 - d0]; per_col];
            let tops = theme::spread(pad, h - pad, &groups, None, 2.0, None);
            mids = Some(
                tops.iter()
                    .map(|g| g[0] as f64 + (d1 - d0) / 2.0)
                    .collect::<Vec<f64>>(),
            );
        }
        let fill = self.opts.truthy("fill", false);
        for (i, hr) in hours.iter().enumerate() {
            let (c, r) = (i / per_col, i % per_col);
            let x0 = pad + c as f64 * col_w;
            let x1 = pad + (c + 1) as f64 * col_w - if c < self.columns - 1 { 12.0 } else { 0.0 };
            // every glyph is centred on the row's middle
            let mid = match &mids {
                Some(m) => m[r],
                None => y + r as f64 * row_h + row_h / 2.0,
            };
            let label_right = x0 + lf.length("12am");
            let (muted, text) = (d.t.muted, d.t.text);
            d.text_right(
                label_right,
                mid - Self::half(&lf, "0"),
                &hour_label(&hr.when),
                &lf,
                muted,
            );
            let g = glyph(hr.code, hr.is_day);
            let c = day_color(d, hr.is_day);
            d.text(
                label_right + if fill { 8.0 } else { 4.0 },
                mid - Self::half(&gf, g),
                g,
                &gf,
                c,
            );
            d.text_right(
                x1,
                mid - Self::half(&tf, "0"),
                &format!("{}{deg}", f0(hr.temp)),
                &tf,
                text,
            );
        }
        if self.opts.is("stale", "icon") && self.src.freshness_text(&snap).is_some() {
            d.stale_mark(pad - 4.0, 4.0, 18.0); // top-left, clear of the summary row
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
    fn coordinates_reject_partial_bool_nan_and_out_of_range() {
        assert_eq!(coordinates(&opts("")), Ok(None));
        for bad in [
            "latitude = 10.0",
            "longitude = 10.0",
            "latitude = true\nlongitude = 10.0",
            "latitude = nan\nlongitude = 10.0",
            "latitude = 91.0\nlongitude = 0.0",
            "latitude = 0.0\nlongitude = -181.0",
        ] {
            assert!(coordinates(&opts(bad)).is_err(), "{bad}");
        }
        assert_eq!(
            coordinates(&opts("latitude = -90.0\nlongitude = 180.0")),
            Ok(Some((-90.0, 180.0)))
        );
    }

    #[test]
    fn open_meteo_parser_filters_past_hours_and_maps_day_night_glyphs() {
        let mut h_times = Vec::new();
        let mut h_temps = Vec::new();
        let mut h_codes = Vec::new();
        let mut h_day = Vec::new();
        for hr in 0..36 {
            let day = 23 + hr / 24;
            h_times.push(format!("2026-09-{day:02}T{:02}:00", hr % 24));
            h_temps.push(if hr == 12 { 101.0 } else { 72.0 });
            h_codes.push(if hr % 2 == 0 { 0 } else { 2 });
            h_day.push(i64::from(hr < 18));
        }
        let data = serde_json::json!({
            "current": {
                "time": "2026-09-23T10:00",
                "temperature_2m": 71.2,
                "relative_humidity_2m": 45.0,
                "weather_code": 0,
                "is_day": 0
            },
            "daily": {"temperature_2m_max": [79.0], "temperature_2m_min": [58.0]},
            "hourly": {
                "time": h_times,
                "temperature_2m": h_temps,
                "weather_code": h_codes,
                "is_day": h_day
            }
        });
        let snap = parse(&data).unwrap();
        assert_eq!(snap.hours.len(), 24);
        assert_eq!(hour_label(&snap.hours[0].when), "11am");
        assert_eq!(deg_for(&snap.hours), "");
        assert_eq!(glyph(0, 0), NIGHT_CLEAR);
        assert_eq!(glyph(1, 0), NIGHT_PARTLY_CLOUDY);
        assert_eq!(glyph(0, 1), code_icon(0));

        // A single null hourly sample is skipped instead of discarding the forecast.
        let mut with_null = data;
        with_null["hourly"]["temperature_2m"][11] = serde_json::Value::Null;
        let snap_null = parse(&with_null).unwrap();
        assert_eq!(snap_null.hours.len(), 24);
        assert_eq!(hour_label(&snap_null.hours[0].when), "12pm");
    }

    #[test]
    fn weather_source_backoff_and_staleness() {
        let src = WeatherSource::new(&opts("latitude = 37.0\nlongitude = -122.0\ninterval = 600"), 600.0).unwrap();
        assert_eq!(src.next_delay(), 600.0);
        src.state.lock().unwrap().error = Some("TimeoutError".into());
        assert_eq!(src.next_delay(), 60.0);
        src.set_sample();
        let snap = src.snapshot().unwrap();
        assert!(src.freshness_text(&snap).is_none());
        src.state.lock().unwrap().error = Some("URLError".into());
        assert!(src.freshness_text(&snap).unwrap().contains("updated "));
    }

    #[test]
    fn forecast_renders_multi_column_fill_and_stale_icon() {
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        for cfg in [
            "columns = 1\nfill = true",
            "columns = 2\nnow = true\nsummary = true\nstale = \"icon\"",
        ] {
            let f = Forecast::new(opts(cfg)).unwrap();
            f.src.set_sample();
            f.src.state.lock().unwrap().error = Some("URLError".into());
            let mut im = Image::rgb(300, 180, [0, 0, 0]);
            f.draw(&mut D::on(&mut im, false), 300, 180);
            assert!(im.data.iter().any(|&v| v > 0), "{cfg}");
        }
        let w = Weather::new(opts("stale = \"icon\"")).unwrap();
        w.src.set_sample();
        let mut im = Image::rgb(300, 180, [0, 0, 0]);
        w.draw(&mut D::on(&mut im, false), 300, 180);
        assert!(im.data.iter().any(|&v| v > 0));
    }
}
