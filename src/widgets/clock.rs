//! The clock, alone or with the weather in one card (clock_weather).

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chrono::NaiveDateTime;

use crate::sun;
use crate::text::Font;
use crate::theme::{self, D, bold, f0, px, pyround, regular, size_of};
use crate::util::{from_ts, local_now, local_ts, mono, strftime};
use crate::widget::{Opts, Widget, interval};
use crate::widgets::weather::{
    HUMIDITY, Hour, Snapshot, WeatherSource, day_color, deg_for, glyph, hour_label,
};

fn bb(f: &Font, s: &str) -> (f64, f64, f64, f64) {
    f.bbox(s)
}

// ---- clock --------------------------------------------------------------------

pub struct Clock {
    opts: Opts,
    interval: f64,
    now: Mutex<NaiveDateTime>,
}

impl Clock {
    pub fn new(opts: Opts) -> Result<Clock, String> {
        // checks every second, but only redraws when the minute changes
        let interval = interval(&opts, 1.0)?;
        Ok(Clock {
            opts,
            interval,
            now: Mutex::new(local_now()),
        })
    }
}

impl Widget for Clock {
    fn kind(&self) -> &'static str {
        "clock"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        *self.now.lock().unwrap() = local_now();
    }

    fn sample(&self) {
        *self.now.lock().unwrap() = crate::sample::date();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        d.card(w, h, None);
        let now = *self.now.lock().unwrap();
        let (text, muted) = (d.t.text, d.t.muted);
        // right-aligned so the AM/PM and date stay put when the hour gains a digit
        let mut right = (w - d.t.pad) as f64;
        if self.opts.truthy("ampm", true) {
            let ampm = bold(34.0);
            d.text(
                right - ampm.length("PM"),
                18.0,
                &strftime(&now, "%p"),
                &ampm,
                muted,
            );
            right -= ampm.length("PM") + 6.0;
        }
        let hm = strftime(&now, self.opts.str_or("format", "%-I:%M"));
        d.text_right(right, -14.0, &hm, &bold(106.0), text);
        d.text_right(
            (w - d.t.pad) as f64,
            (h - 46) as f64,
            &strftime(&now, "%a, %b %-d"),
            &regular(32.0),
            muted,
        );
    }
}

// ---- clock_weather --------------------------------------------------------------

type SunCache = Option<(i64, Option<(f64, f64)>)>;

/// Clock and weather in one card: time | current conditions | hourly list.
pub struct ClockWeather {
    opts: Opts,
    interval: f64,
    now: Mutex<NaiveDateTime>,
    weather: Arc<WeatherSource>,
    weather_due: Arc<Mutex<f64>>,
    fetching: Arc<AtomicBool>,
    /// align = "time": the time card in the same row (its options and box size)
    partner: Option<(Opts, i32, i32)>,
    sun_cache: Mutex<SunCache>,
}

/// What _row_time_geometry measures: (date font, date column right, time right, time
/// font, time y, digit ink top, digit ink bottom).
struct Geometry {
    date_f: Arc<Font>,
    col_right: f64,
    time_right: f64,
    time_f: Arc<Font>,
    time_y: f64,
    dy0: f64,
    dy1: f64,
}

impl ClockWeather {
    pub fn new(opts: Opts, partner: Option<(Opts, i32, i32)>) -> Result<ClockWeather, String> {
        if opts.is("style", "band") {
            for (name, default, minimum) in [
                ("hours", 0, 0),
                ("gap", 22, 0),
                ("time_size", 60, 1),
                ("date_size", 20, 1),
                ("temp_size", 60, 1),
                ("hilo_size", 18, 1),
            ] {
                let ok = match opts.get(name) {
                    None => default >= minimum,
                    Some(toml::Value::Integer(v)) => *v >= minimum,
                    Some(_) => false,
                };
                if !ok {
                    return Err(format!(
                        "{name} must be an integer >= {minimum} for band style"
                    ));
                }
            }
        }
        let mut weather_opts = opts.clone();
        if let Some(wi) = weather_opts.0.remove("weather_interval") {
            weather_opts.0.insert("interval".into(), wi);
        } else {
            weather_opts.0.remove("interval");
        }
        let weather = Arc::new(WeatherSource::new(&weather_opts, 600.0)?);
        let default_interval = if opts.is("show", "weather") {
            weather.interval
        } else {
            1.0
        };
        let interval = interval(&opts, default_interval)?;
        Ok(ClockWeather {
            opts,
            interval,
            now: Mutex::new(local_now()),
            weather,
            weather_due: Arc::new(Mutex::new(0.0)),
            fetching: Arc::new(AtomicBool::new(false)),
            partner,
            sun_cache: Mutex::new(None),
        })
    }

    fn now(&self) -> NaiveDateTime {
        *self.now.lock().unwrap()
    }

    fn fmt(&self) -> &str {
        self.opts.str_or("format", "%-I:%M")
    }

    // ---- style = "band" ----

    /// One pane: time over the date; weather icon and temperature; hi/lo/humidity column;
    /// then, with `hours` > 0, an hourly forecast in columns filling the rest.
    fn draw_band(&self, d: &mut D, w: f64, h: f64) {
        let o = &self.opts;
        let now = self.now();
        let pad = d.t.pad as f64;
        let (text, muted, track) = (d.t.text, d.t.muted, d.t.track);
        let gap = o.int("gap", 22) as f64;
        let time_f = bold(o.int("time_size", 60) as f64);
        let date_f = regular(o.int("date_size", 20) as f64);
        let am_f = bold(px(size_of(&time_f) * 0.3) as f64);
        let stamp = strftime(&now, self.fmt());
        let date = strftime(&now, "%a, %b %-d");
        let (_, ty0, _, ty1) = bb(&time_f, "0");
        let (_, dy0, _, dy1) = bb(&date_f, "0");
        let block = (ty1 - ty0) + 10.0 + (dy1 - dy0); // time + date, centred vertically
        let top = (h - block) / 2.0;
        d.text(pad, top - ty0, &stamp, &time_f, text);
        let time_w = time_f.length("12:59").max(time_f.length(&stamp));
        let ampm = o.truthy("ampm", true);
        let am_w = if ampm { am_f.length("AM") + 5.0 } else { 0.0 };
        if ampm {
            let (_, ay0, _, _) = bb(&am_f, "AM");
            d.text(
                pad + time_f.length(&stamp) + 5.0,
                top - ay0,
                &strftime(&now, "%p"),
                &am_f,
                muted,
            );
        }
        d.text(
            pad + 2.0,
            top + (ty1 - ty0) + 10.0 - dy0,
            &date,
            &date_f,
            muted,
        );
        let mut x = pad
            + (time_w + am_w)
                .max(date_f.length("Wed, Sep 30"))
                .max(date_f.length(&date))
            + gap;

        let Some(snap) = self.weather.snapshot() else {
            let msg = self
                .weather
                .error()
                .unwrap_or_else(|| "loading weather…".into());
            d.text(x, h / 2.0 - 12.0, &msg, &regular(18.0), muted);
            return;
        };
        let icon = glyph(snap.code, snap.is_day);
        let temp_f = bold(o.int("temp_size", 60) as f64);
        let icon_f = regular(px(size_of(&temp_f) * 0.62) as f64);
        let (ix0, iy0, ix1, iy1) = bb(&icon_f, icon);
        let c = day_color(d, snap.is_day);
        d.text(x - ix0, h / 2.0 - (iy0 + iy1) / 2.0, icon, &icon_f, c);
        x += ix1 - ix0 + 8.0;
        let temp = format!("{}°", f0(snap.temperature));
        let (_, py0, _, py1) = bb(&temp_f, &temp);
        let tw = temp_f.length("100°");
        d.text_right(x + tw, h / 2.0 - (py0 + py1) / 2.0, &temp, &temp_f, text);
        x += tw + 16.0;
        let hf = bold(o.int("hilo_size", 18) as f64);
        let rows = [
            (format!("↑{}°", f0(snap.high)), d.t.red),
            (format!("↓{}°", f0(snap.low)), d.t.cyan),
            (
                format!("{HUMIDITY}{}", theme::pct_text(snap.humidity)),
                muted,
            ),
        ];
        let hw = rows
            .iter()
            .map(|(t, _)| hf.length(t))
            .fold(f64::MIN, f64::max);
        let (_, hy0, _, hy1) = bb(&hf, "0");
        let step = ((h - 16.0) / 3.0).min((hy1 - hy0) + 10.0);
        for (i, (t, c)) in rows.iter().enumerate() {
            let cy = h / 2.0 + (i as f64 - 1.0) * step;
            d.text_right(x + hw, cy - (hy0 + hy1) / 2.0, t, &hf, *c);
        }
        if o.is("stale", "icon") && self.weather.freshness_text(&snap).is_some() {
            d.stale_mark(x - 12.0, 4.0, 18.0);
        }
        x += hw + gap;

        let (lf, gf, vf) = (bold(15.0), regular(22.0), bold(18.0));
        let n = (o.int("hours", 0).max(0) as usize).min(snap.hours.len());
        let mut hours: &[Hour] = &snap.hours[..n];
        if !hours.is_empty() {
            let deg = deg_for(hours);
            let min_col = lf
                .length("12pm")
                .max(vf.length(&format!("107{deg}")))
                .max(bb(&gf, glyph(0, 1)).2)
                + 8.0;
            let fit = (((w - pad - x) / min_col).floor() as i64).max(0) as usize;
            hours = &hours[..hours.len().min(fit)];
        }
        if hours.is_empty() {
            return;
        }
        d.line(
            &[(x - gap / 2.0, 12.0), (x - gap / 2.0, h - 13.0)],
            track,
            1,
        );
        let col = (w - pad - x) / hours.len() as f64;
        let deg = deg_for(hours);
        for (i, hr) in hours.iter().enumerate() {
            let cx = x + (i as f64 + 0.5) * col;
            let parts = [
                (hour_label(&hr.when), &lf, muted, h * 0.24),
                (
                    glyph(hr.code, hr.is_day).to_string(),
                    &gf,
                    day_color(d, hr.is_day),
                    h * 0.5,
                ),
                (format!("{}{deg}", f0(hr.temp)), &vf, text, h * 0.77),
            ];
            for (t, f, fill, cy) in parts {
                let (x0, y0, x1, y1) = bb(f, &t);
                d.text(cx - (x0 + x1) / 2.0, cy - (y0 + y1) / 2.0, &t, f, fill);
            }
        }
    }

    // ---- style = "dense" ----

    /// Small clock, separate current conditions, and five hourly rows.
    fn draw_dense(&self, d: &mut D, w: f64, h: f64) {
        let shown_hours = self.opts.int("hours", 5).clamp(0, 5) as usize;
        let (clock_end, forecast_start) = (222.0, w - 189.0);
        let (text, muted, track) = (d.t.text, d.t.muted, d.t.track);
        d.line(
            &[(clock_end - 1.0, 10.0), (clock_end - 1.0, h - 11.0)],
            track,
            1,
        );
        if shown_hours > 0 {
            d.line(
                &[(forecast_start, 10.0), (forecast_start, h - 11.0)],
                track,
                1,
            );
        }
        let pad = d.t.pad as f64;
        let now = self.now();
        let stamp = strftime(&now, self.fmt());
        let time_f = bold(56.0);
        d.text(pad, 10.0, &stamp, &time_f, text);
        if self.opts.truthy("ampm", true) {
            let ampm_x = (clock_end - 32.0).min(pad + time_f.length(&stamp) + 5.0);
            d.text(ampm_x, 24.0, &strftime(&now, "%p"), &bold(17.0), muted);
        }
        d.text(
            16.0,
            h - 36.0,
            &strftime(&now, "%a, %b %-d"),
            &regular(20.0),
            muted,
        );

        let Some(snap) = self.weather.snapshot() else {
            let msg = self
                .weather
                .error()
                .unwrap_or_else(|| "loading weather…".into());
            d.text(clock_end + 10.0, 42.0, &msg, &regular(18.0), muted);
            return;
        };
        let c = day_color(d, snap.is_day);
        d.text(
            clock_end + 8.0,
            12.0,
            glyph(snap.code, snap.is_day),
            &regular(48.0),
            c,
        );
        d.text(
            clock_end + 60.0,
            1.0,
            &format!("{}°", f0(snap.temperature)),
            &bold(65.0),
            text,
        );
        let pad = d.t.pad as f64;
        let right = if shown_hours == 0 {
            w - pad
        } else {
            forecast_start - 13.0
        };
        let f = bold(22.0);
        let (red, cyan, yellow) = (d.t.red, d.t.cyan, d.t.yellow);
        d.text_right(right, 9.0, &format!("↑{}°", f0(snap.high)), &f, red);
        d.text_right(right, 39.0, &format!("↓{}°", f0(snap.low)), &f, cyan);
        let humidity = format!("{HUMIDITY}{}%", pyround(snap.humidity) as i64);
        d.text_right(right, 69.0, &humidity, &bold(18.0), muted);
        if let Some(age) = self.weather.freshness_text(&snap) {
            d.text(clock_end + 10.0, h - 23.0, &age, &regular(13.0), yellow);
        }
        for (i, hr) in snap.hours.iter().take(shown_hours).enumerate() {
            let y = 18.0 + 20.0 * i as f64;
            d.text(
                forecast_start + 9.0,
                y,
                &hour_label(&hr.when),
                &bold(14.0),
                muted,
            );
            let c = day_color(d, hr.is_day);
            d.text(
                forecast_start + 70.0,
                y - 2.0,
                glyph(hr.code, hr.is_day),
                &regular(20.0),
                c,
            );
            d.text_right(
                w - 16.0,
                y - 1.0,
                &format!("{}°", f0(hr.temp)),
                &bold(18.0),
                text,
            );
        }
    }

    // ---- default arrangement: clock | current | hourly ----

    fn draw_clock(&self, d: &mut D, right: f64, h: f64) {
        let now = self.now();
        let o = &self.opts;
        let (text, muted) = (d.t.text, d.t.muted);
        if o.truthy("ampm_behind", false) {
            // AM/PM as a huge faint watermark behind the whole time
            let time_f = bold(o.int("time_size", 132) as f64);
            let time_y = -4.0;
            if o.truthy("ampm", true) {
                // as wide as the two minute digits, capped so the letters fit the card
                let ampm = strftime(&now, "%p");
                let rf = bold(100.0);
                let (_, ry0, _, ry1) = bb(&rf, &ampm);
                let by_width = 2.0 * time_f.length("0") / (rf.length("M") / 100.0);
                let by_height = (h - 16.0) / ((ry1 - ry0) / 100.0);
                let pm_f = bold(by_width.min(by_height).trunc());
                let (_, py0, _, py1) = bb(&pm_f, &ampm);
                let faint = theme::blend(d.t.card, muted, 0.15);
                d.text_right(right, h / 2.0 - (py0 + py1) / 2.0, &ampm, &pm_f, faint);
            }
            let hm = strftime(&now, self.fmt());
            if o.truthy("condense_one", true) {
                d.time_right(right, time_y, &hm, &time_f, text);
            } else {
                d.text_right(right, time_y, &hm, &time_f, text);
            }
            let date_size = o.int("date_size", 38) as f64;
            d.text_right(
                right,
                h - 16.0 - date_size,
                &strftime(&now, "%a, %b %-d"),
                &regular(date_size),
                muted,
            );
            return;
        }
        let big = bold(108.0);
        let time_right = if o.truthy("ampm", true) {
            let ampm = bold(38.0);
            let pm_w = ampm.length("PM");
            d.text(right - pm_w, 30.0, &strftime(&now, "%p"), &ampm, muted);
            right - pm_w - 6.0
        } else {
            right
        };
        d.text_right(time_right, 6.0, &strftime(&now, self.fmt()), &big, text);
        d.text_right(
            right,
            h - 62.0,
            &strftime(&now, "%a, %b %-d"),
            &regular(38.0),
            muted,
        );
    }

    fn draw_current(&self, d: &mut D, left: f64, right: f64, snap: Option<&Snapshot>) {
        let o = &self.opts;
        let (text, muted) = (d.t.text, d.t.muted);
        let Some(snap) = snap else {
            let msg = self
                .weather
                .error()
                .unwrap_or_else(|| "loading weather…".into());
            d.text(left, 20.0, &msg, &regular(18.0), muted);
            return;
        };
        let icon = glyph(snap.code, snap.is_day);
        let behind = o.truthy("icon_behind", false);
        if !behind {
            let c = d.t.orange;
            d.text(left, 8.0, icon, &regular(84.0), c);
        }
        // hi / lo / humidity column on the far right; temp right-aligned against it
        let hs = o.int("hilo_size", 24) as f64;
        let f = bold(hs);
        let step = hs + 6.0;
        let (red, cyan) = (d.t.red, d.t.cyan);
        d.text_right(right, 10.0, &format!("↑{}°", f0(snap.high)), &f, red);
        d.text_right(right, 10.0 + step, &format!("↓{}°", f0(snap.low)), &f, cyan);
        if snap.humidity >= o.num("humidity_min", 0.0) {
            d.text_right(
                right,
                10.0 + 2.0 * step,
                &format!("{HUMIDITY}{}", theme::pct_text(snap.humidity)),
                &f,
                muted,
            );
        }
        let col = right - f.length("↑100°") - 12.0;
        let ts = o.int("temp_size", 90) as f64;
        let temp = format!("{}°", f0(snap.temperature));
        // shrink-to-fit: a third digit shrinks the number instead of growing into the clock
        let temp_f = theme::fit_font(&temp, ts, col - left - 6.0, "bold");
        let temp_y = -6.0 - 0.5 * (ts - 90.0) + (ts - size_of(&temp_f)) * 0.45;
        if behind {
            // big faint glyph centred directly behind the temperature digits
            let tx = col - temp_f.length(&temp);
            let (x0, y0, x1, y1) = bb(&temp_f, &temp);
            let (x0, y0, x1, y1) = (x0 + tx, y0 + temp_y, x1 + tx, y1 + temp_y);
            let icon_f = regular(px(ts * 4.0 / 3.0) as f64);
            let (ix0, iy0, ix1, iy1) = bb(&icon_f, icon);
            let faint = theme::blend(d.t.card, d.t.orange, 0.2);
            d.text(
                (x0 + x1) / 2.0 - (ix0 + ix1) / 2.0,
                (y0 + y1) / 2.0 - (iy0 + iy1) / 2.0,
                icon,
                &icon_f,
                faint,
            );
        }
        d.text_right(col, temp_y, &temp, &temp_f, text);
        if let Some(age) = self.weather.freshness_text(snap) {
            if o.is("stale", "icon") {
                d.stale_mark(left - 14.0, 6.0, 24.0);
            } else {
                d.text(left, 88.0, &age, &regular(14.0), muted);
            }
        }
    }

    fn draw_hourly(&self, d: &mut D, left: f64, right: f64, h: f64, snap: Option<&Snapshot>) {
        let Some(snap) = snap else { return };
        let n = (self.opts.int("hours", 5).max(0) as usize).min(snap.hours.len());
        let hours = &snap.hours[..n];
        if hours.is_empty() {
            return;
        }
        let top = h - 78.0; // anchored to the bottom so shorter panes keep the forecast intact
        let col = (right - left) / hours.len() as f64;
        // any 3-digit (or negative 2-digit) temp: drop "°" so 7 columns never collide
        let deg = deg_for(hours);
        if self.opts.truthy("hourly_icon_behind", false) {
            self.draw_hourly_behind(d, hours, left, col, top + 6.0, deg);
            return;
        }
        let (small, icon_f, temp_f) = (bold(16.0), regular(26.0), bold(22.0));
        let (text, muted) = (d.t.text, d.t.muted);
        for (i, hr) in hours.iter().enumerate() {
            let cx = left + i as f64 * col + col / 2.0;
            // stacked per column: hour, icon, temperature
            let parts = [
                (hour_label(&hr.when), &small, top, muted),
                (
                    glyph(hr.code, hr.is_day).to_string(),
                    &icon_f,
                    top + 20.0,
                    day_color(d, hr.is_day),
                ),
                (format!("{}{deg}", f0(hr.temp)), &temp_f, top + 48.0, text),
            ];
            for (t, f, y, c) in parts {
                d.text(cx - f.length(&t) / 2.0, y, &t, f, c);
            }
        }
    }

    /// Hour label on top; the temperature below it with a faint weather glyph behind.
    fn draw_hourly_behind(
        &self,
        d: &mut D,
        hours: &[Hour],
        left: f64,
        col: f64,
        top: f64,
        deg: &str,
    ) {
        let (small, temp_f, icon_f) = (bold(17.0), bold(24.0), regular(52.0));
        let (text, muted) = (d.t.text, d.t.muted);
        for (i, hr) in hours.iter().enumerate() {
            let cx = left + i as f64 * col + col / 2.0;
            let label = hour_label(&hr.when);
            d.text(cx - small.length(&label) / 2.0, top, &label, &small, muted);
            let temp_s = format!("{}{deg}", f0(hr.temp));
            let tx = cx - temp_f.length(&temp_s) / 2.0;
            let ty = top + 30.0;
            let (x0, y0, x1, y1) = bb(&temp_f, &temp_s);
            let (x0, y0, x1, y1) = (x0 + tx, y0 + ty, x1 + tx, y1 + ty);
            let icon = glyph(hr.code, hr.is_day);
            let (ix0, iy0, ix1, iy1) = bb(&icon_f, icon);
            let tint = day_color(d, hr.is_day);
            let faint = theme::blend(d.t.card, tint, 0.3);
            d.text(
                (x0 + x1) / 2.0 - (ix0 + ix1) / 2.0,
                (y0 + y1) / 2.0 - (iy0 + iy1) / 2.0,
                icon,
                &icon_f,
                faint,
            );
            d.text(tx, ty, &temp_s, &temp_f, text);
        }
    }

    // ---- arrangement = "row" ----

    /// [date] [time] | [condition + temp] [hi/lo/humidity] [hourly list], side by side.
    fn draw_row(&self, d: &mut D, w: f64, h: f64) {
        let show = self.opts.str_or("show", "both");
        let split = self.opts.num("split", 0.5);
        let pad = d.t.pad as f64;
        if show != "weather" {
            let right = if show == "time" {
                w - pad
            } else {
                pyround(w * split) - 4.0
            };
            self.draw_row_time(d, right, h);
        }
        if show == "time" {
            return;
        }
        let mid = pyround(w * split); // time | weather boundary
        let left = if show == "weather" {
            pad
        } else {
            mid + self.opts.int("gap", 14) as f64
        };
        self.draw_row_weather(d, left, w, h);
    }

    /// Measure the date column and time digits for drawing or weather alignment.
    fn row_time_geometry(opts: &Opts, t: &theme::Theme, time_right: f64, h: f64) -> Geometry {
        let pad = t.pad as f64;
        let date_f = regular(opts.int("date_size", 28) as f64);
        let col_w = date_f.length("Wed");
        let mut time_right = time_right;
        let (col_right, time_left);
        if opts.str_or("date_side", "left") == "right" {
            col_right = time_right;
            time_right -= col_w + 14.0;
            time_left = pad;
        } else {
            col_right = pad + col_w;
            time_left = col_right + 14.0;
        }
        let style = opts.str_or("ampm_style", "watermark");
        let ampm = opts.truthy("ampm", true);
        if ampm && style == "raised" {
            // small AM/PM top-right of the digits, like a superscript: reserve its width
            let raised_f = bold(opts.int("ampm_size", 22) as f64);
            time_right -= raised_f.length("AM") + 6.0;
        }
        let below = ampm && style == "below";
        let mut room = if t.margin.is_none() {
            h - 16.0
        } else {
            h - 2.0 * pad
        };
        let (mut by0, mut by1) = (0.0, 0.0);
        if below {
            // small AM/PM under the digits, right-aligned with them: leave it a line
            let below_f = bold(opts.int("ampm_size", 18) as f64);
            (_, by0, _, by1) = bb(&below_f, "AM");
            room -= by1 - by0 + if t.margin.is_none() { 8.0 } else { 6.0 };
        }
        // time: as large as fits beside the date column, and within the card height
        let (_, ry0, _, ry1) = bb(&bold(100.0), "0");
        let max_by_height = (room / ((ry1 - ry0) / 100.0)).trunc();
        let size = (opts.int("time_size", 112) as f64).min(max_by_height);
        let time_f = theme::fit_font("12:59", size, time_right - time_left, "bold");
        let (_, dy0, _, dy1) = bb(&time_f, "0");
        let mut time_y = h / 2.0 - (dy0 + dy1) / 2.0;
        if below && t.margin.is_some() {
            // digits on the top margin (the line on the bottom one)
            time_y = pad - dy0;
        } else if below {
            // digits and AM/PM line spaced evenly: the same gap above, between and below
            time_y = (h - (dy1 - dy0) - (by1 - by0)) / 3.0 - dy0;
        }
        Geometry {
            date_f,
            col_right,
            time_right,
            time_f,
            time_y,
            dy0,
            dy1,
        }
    }

    /// Date column (left, or right with date_side = "right"), then the time as large as fits.
    fn draw_row_time(&self, d: &mut D, time_right: f64, h: f64) {
        let now = self.now();
        let o = &self.opts;
        let (text, muted) = (d.t.text, d.t.muted);
        let pad = d.t.pad as f64;
        let faint = theme::blend(d.t.card, muted, 0.15);
        let g = Self::row_time_geometry(o, &d.t, time_right, h);
        let (time_right, time_f, time_y, dy0, dy1) =
            (g.time_right, g.time_f.clone(), g.time_y, g.dy0, g.dy1);
        let (first, step) = if d.t.margin.is_none() {
            (8.0, (h - 20.0) / 3.0)
        } else {
            // "Wed" on the top margin, the day's digits on the bottom one, the month between
            let (c0, c1) = theme::ink(&g.date_f, "0");
            let first = pad - c0;
            (first, ((h - pad - c1) - first) / 2.0)
        };
        for (i, part) in [
            strftime(&now, "%a"),
            strftime(&now, "%b"),
            strftime(&now, "%-d"),
        ]
        .iter()
        .enumerate()
        {
            d.text_right(
                g.col_right,
                px(first + i as f64 * step) as f64,
                part,
                &g.date_f,
                muted,
            );
        }
        let style = o.str_or("ampm_style", "watermark");
        let ampm_on = o.truthy("ampm", true);
        let ampm = strftime(&now, "%p");
        if ampm_on && style == "below" {
            let below_f = bold(o.int("ampm_size", 18) as f64);
            let (_, by0, _, by1) = bb(&below_f, "AM");
            let line_y = if d.t.margin.is_none() {
                // midway between digits and card bottom
                (time_y + dy1 + h - (by1 - by0)) / 2.0 - by0
            } else {
                // its text on the bottom margin
                h - pad - by1
            };
            let sun_times = if o.truthy("sun", false) {
                self.sun_times()
            } else {
                None
            };
            if let Some(times) = sun_times {
                // spread under the widest time ("12:59"), so the spacing never changes
                // when the hour drops to one digit
                self.draw_sun_line(
                    d,
                    time_right - time_f.length("12:59"),
                    time_right,
                    px(line_y) as f64,
                    &below_f,
                    &ampm,
                    times,
                );
            } else {
                d.text_right(time_right, line_y, &ampm, &below_f, muted);
            }
        } else if ampm_on && style == "raised" {
            let raised_f = bold(o.int("ampm_size", 22) as f64);
            let (_, ay0, _, _) = bb(&raised_f, "AM");
            d.text(
                time_right + 6.0,
                time_y + dy0 - ay0,
                &ampm,
                &raised_f,
                muted,
            );
        } else if ampm_on && style == "side" {
            // plain AM/PM just left of the digits, top-aligned with them
            let hm_w = time_f.length(&strftime(&now, self.fmt()));
            let af = bold(px(size_of(&time_f) * 0.3) as f64);
            let (_, ay0, _, _) = bb(&af, "AM");
            d.text_right(
                time_right - hm_w - 12.0,
                time_y + dy0 - ay0,
                &ampm,
                &af,
                muted,
            );
        } else if ampm_on {
            let rf = bold(100.0);
            let (_, ry0, _, ry1) = bb(&rf, &ampm);
            let by_width = 2.0 * time_f.length("0") / (rf.length("M") / 100.0);
            let by_height = (h - 16.0) / ((ry1 - ry0) / 100.0);
            let pm_f = bold(by_width.min(by_height).trunc());
            let (_, py0, _, py1) = bb(&pm_f, &ampm);
            d.text_right(time_right, h / 2.0 - (py0 + py1) / 2.0, &ampm, &pm_f, faint);
        }
        d.text_right(
            time_right,
            time_y,
            &strftime(&now, self.fmt()),
            &time_f,
            text,
        );
    }

    /// (next sunrise, next sunset) at the weather location, recomputed at most once a minute.
    fn sun_times(&self) -> Option<(f64, f64)> {
        let now = local_ts(&self.now());
        let minute = (now / 60.0).floor() as i64;
        let mut cache = self.sun_cache.lock().unwrap();
        if let Some((m, v)) = *cache
            && m == minute {
                return v;
            }
        let (lat, lon) = self.weather.location?;
        let found = sun::events(lat, lon, now, now + 36.0 * 3600.0);
        let rise = found.iter().find(|e| e.1).map(|e| e.0);
        let fall = found.iter().find(|e| !e.1).map(|e| e.0);
        let v = match (rise, fall) {
            (Some(r), Some(f)) if r != 0.0 && f != 0.0 => Some((r, f)),
            _ => None,
        };
        *cache = Some((minute, v));
        v
    }

    /// The line under the time: AM/PM, then sunrise and sunset with their icons and
    /// 12-hour times, spread across the digits' width.
    #[allow(clippy::too_many_arguments)]
    fn draw_sun_line(
        &self,
        d: &mut D,
        left: f64,
        right: f64,
        y: f64,
        f: &Font,
        ampm: &str,
        times: (f64, f64),
    ) {
        let (_, y0, _, y1) = bb(f, "0");
        let (y0, y1) = (y0 + y, y1 + y);
        let box_ = px(size_of(f) * 1.05) as f64;
        let suns = [
            ("\u{F059C}", strftime(&from_ts(times.0), "%-I:%M")),
            ("\u{F059B}", strftime(&from_ts(times.1), "%-I:%M")),
        ];
        let mut widths = vec![f.length(ampm)];
        widths.extend(suns.iter().map(|(_, t)| box_ + 5.0 + f.length(t)));
        let total: f64 = widths.iter().sum();
        let gap = 14f64.max((right - left - total) / 2.0);
        let mut x = right - total - 2.0 * gap;
        let (muted, orange) = (d.t.muted, d.t.orange);
        d.text(x, y, ampm, f, muted);
        x += widths[0] + gap;
        for ((icon, t), width) in suns.iter().zip(&widths[1..]) {
            d.glyph_icon(x, (y0 + y1) / 2.0, icon, box_, Some(orange), false);
            d.text(x + box_ + 5.0, y, t, f, muted);
            x += width + gap;
        }
    }

    /// Current temperature and conditions, hi/lo/humidity, optional hourly list.
    fn draw_row_weather(&self, d: &mut D, left: f64, w: f64, h: f64) {
        let o = &self.opts;
        let pad = d.t.pad as f64;
        let (text, muted, red, cyan) = (d.t.text, d.t.muted, d.t.red, d.t.cyan);
        let Some(snap) = self.weather.snapshot() else {
            let msg = self
                .weather
                .error()
                .unwrap_or_else(|| "loading weather…".into());
            d.text(left, h / 2.0 - 12.0, &msg, &regular(18.0), muted);
            return;
        };

        // hourly list on the far right: "11am [icon] 72°" rows; forecast = false: none
        let n = if o.truthy("forecast", true) {
            (o.int("hours", 5).max(0) as usize).min(snap.hours.len())
        } else {
            0
        };
        let hours = &snap.hours[..n];
        let (lf, tf, gf) = (bold(16.0), bold(18.0), regular(20.0));
        let list_right = w - pad;
        let list_left = if hours.is_empty() {
            list_right + 16.0
        } else {
            list_right - lf.length("12am") - 30.0 - tf.length("100°")
        };
        if !hours.is_empty() {
            let row = (h - 16.0) / hours.len() as f64;
            let label_right = list_left + lf.length("12am");
            for (i, hr) in hours.iter().enumerate() {
                let ry = 8.0 + i as f64 * row + (row - 20.0) / 2.0;
                d.text_right(label_right, ry + 1.0, &hour_label(&hr.when), &lf, muted);
                let c = day_color(d, hr.is_day);
                d.text(
                    label_right + 5.0,
                    ry - 1.0,
                    glyph(hr.code, hr.is_day),
                    &gf,
                    c,
                );
                d.text_right(list_right, ry, &format!("{}°", f0(hr.temp)), &tf, text);
            }
        }

        // hi / lo / humidity column, digits aligned (same font, right-aligned)
        let hs = o.int("hilo_size", 22) as f64;
        let hf = bold(hs);
        let hilo_right = list_left - 16.0;
        // hilo_style = "below": one small line under the temperature, right-aligned with it
        let hilo_on = o.truthy("hilo", true);
        let hilo_below = hilo_on && o.is("hilo_style", "below");
        let temp_right = if hilo_below {
            hilo_right
        } else if hilo_on {
            let hstep = (h - 20.0) / 3.0;
            d.text_right(hilo_right, 8.0, &format!("↑{}°", f0(snap.high)), &hf, red);
            d.text_right(
                hilo_right,
                8.0 + hstep,
                &format!("↓{}°", f0(snap.low)),
                &hf,
                cyan,
            );
            d.text_right(
                hilo_right,
                8.0 + 2.0 * hstep,
                &format!("{HUMIDITY}{}", theme::pct_text(snap.humidity)),
                &hf,
                muted,
            );
            hilo_right - hf.length("↑100°") - 14.0
        } else {
            hilo_right
        };

        // current temperature and condition fit between the left edge and hi/lo
        let temp = format!("{}°", f0(snap.temperature));
        let icon = glyph(snap.code, snap.is_day);
        let icon_left = o.truthy("icon_left", false);
        let mut matched = None;
        if o.is("align", "time")
            && let Some((popts, pw, ph)) = &self.partner {
                let g = Self::row_time_geometry(popts, &d.t, (*pw - d.t.pad) as f64, *ph as f64);
                matched = Some((size_of(&g.time_f), g.time_y + g.dy1));
            }
        let temp_f;
        let mut icon_f = None;
        let mut ib = (0.0, 0.0, 0.0, 0.0);
        if icon_left && hilo_below {
            // the temperature keeps its size (a third digit narrows the icon instead)
            temp_f = bold(matched.map_or(o.int("temp_size", 96) as f64, |m| m.0));
        } else if icon_left {
            // align = "time": the time card's digit size, if it fits (3-digit temps shrink)
            let mut size = matched.map_or(o.int("temp_size", 96) as f64, |m| m.0);
            loop {
                let tf_ = bold(size);
                let if_ = regular(12f64.max(px(size * 0.58) as f64));
                ib = bb(&if_, icon);
                let fits = tf_.length(&temp) + (ib.2 - ib.0) + 8.0 <= temp_right - left;
                if fits || size <= 12.0 {
                    temp_f = tf_;
                    icon_f = Some(if_);
                    break;
                }
                size -= 1.0;
            }
        } else {
            temp_f = theme::fit_font(
                &temp,
                o.int("temp_size", 96) as f64,
                temp_right - left,
                "bold",
            );
        }
        let (x0, y0, x1, y1) = bb(&temp_f, &temp);
        let tx = temp_right - temp_f.length(&temp);
        let mut ty = h / 2.0 - (y0 + y1) / 2.0;
        if let Some(m) = matched {
            // digits sit on the same bottom line as the time's
            ty = m.1 - y1;
        }
        let mut line_left = 0.0;
        if hilo_below {
            // the line's ink starts 8 px under the digits; beside the time, midway between
            // the digits and the card bottom, as the AM/PM line is
            let below_f = bold(o.int("hilo_size", 18) as f64);
            let (_, by0, _, by1) = bb(&below_f, "AM");
            let line_y = if matched.is_some() && d.t.margin.is_some() {
                h - pad - by1 // on the bottom margin, level with the AM/PM line
            } else if matched.is_some() {
                (ty + y1 + h - (by1 - by0)) / 2.0 - by0
            } else {
                ty + y1 + 8.0 - by0
            };
            // no arrows or drop: red high, cyan low and muted humidity say which is which
            let fields = [
                (format!("{}°", f0(snap.high)), red),
                (format!("{}°", f0(snap.low)), cyan),
                (theme::pct_text(snap.humidity), muted),
            ];
            d.fields_right(temp_right, line_y, &fields, &below_f, " ");
            let joined: Vec<&str> = fields.iter().map(|(t, _)| t.as_str()).collect();
            line_left = temp_right - below_f.length(&joined.join(" "));
        }
        let day_c = day_color(d, snap.is_day);
        if icon_left && hilo_below {
            // as large as the card's height allows, centred in the space left of the digits
            let limit = tx.min(line_left) - 10.0;
            let hb = if d.t.margin.is_none() {
                20.0
            } else {
                2.0 * pad
            };
            let box_ = 12.max(px(h - hb).min(px(limit - left))) as f64;
            d.glyph_icon((left + limit) / 2.0, h / 2.0, icon, box_, Some(day_c), true);
        } else if icon_left {
            let (_, iy0, ix1, iy1) = ib;
            d.text(
                tx - ix1 - 8.0,
                ty + (y0 + y1) / 2.0 - (iy0 + iy1) / 2.0,
                icon,
                icon_f.as_ref().unwrap(),
                day_c,
            );
        } else {
            let icon_f = regular(px(size_of(&temp_f) * 4.0 / 3.0) as f64);
            let (ix0, iy0, ix1, iy1) = bb(&icon_f, icon);
            let (cx, cy) = (tx + (x0 + x1) / 2.0, ty + (y0 + y1) / 2.0);
            let faint = theme::blend(d.t.card, d.t.orange, 0.2);
            d.text(
                cx - (ix0 + ix1) / 2.0,
                cy - (iy0 + iy1) / 2.0,
                icon,
                &icon_f,
                faint,
            );
        }
        d.text(tx, ty, &temp, &temp_f, text);
        if o.is("stale", "icon") && self.weather.freshness_text(&snap).is_some() {
            d.stale_mark(left, 6.0, 22.0);
        }
    }
}

impl Widget for ClockWeather {
    fn kind(&self) -> &'static str {
        "clock_weather"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        *self.now.lock().unwrap() = local_now();
        if self.opts.is("show", "time") || self.weather.location.is_none() {
            return;
        }
        if self.opts.is("show", "weather") {
            if mono() >= *self.weather_due.lock().unwrap() {
                self.weather.update();
                *self.weather_due.lock().unwrap() = mono() + self.weather.next_delay();
            }
            return;
        }
        // weather is slow (HTTP): fetch it off to the side so the clock never stalls
        if mono() >= *self.weather_due.lock().unwrap()
            && self
                .fetching
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            struct Reset(Arc<AtomicBool>);
            impl Drop for Reset {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let (weather, due, fetching) = (
                self.weather.clone(),
                self.weather_due.clone(),
                self.fetching.clone(),
            );
            std::thread::spawn(move || {
                let _reset = Reset(fetching);
                weather.update();
                *due.lock().unwrap() = mono() + weather.next_delay();
            });
        }
    }

    fn update_once(&self) {
        *self.now.lock().unwrap() = local_now();
        if self.opts.is("show", "time") || self.weather.location.is_none() {
            return;
        }
        self.weather.update();
    }

    fn sample(&self) {
        let date = crate::sample::date();
        *self.now.lock().unwrap() = date;
        self.weather.set_sample();
        // next sunrise (tomorrow 6:59) and sunset (today 6:58 pm) for `sun = true`
        use chrono::Timelike;
        let rise = (date + chrono::TimeDelta::days(1))
            .with_hour(6)
            .unwrap()
            .with_minute(59)
            .unwrap();
        let set = date.with_hour(18).unwrap().with_minute(58).unwrap();
        let minute = (crate::sample::now() / 60.0).floor() as i64;
        *self.sun_cache.lock().unwrap() = Some((minute, Some((local_ts(&rise), local_ts(&set)))));
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        d.card(w, h, None);
        let (wf, hf) = (w as f64, h as f64);
        if self.opts.is("style", "dense") {
            self.draw_dense(d, wf, hf);
            return;
        }
        if self.opts.is("style", "band") {
            self.draw_band(d, wf, hf);
            return;
        }
        if self.opts.is("arrangement", "row") {
            self.draw_row(d, wf, hf);
            return;
        }
        let mid = (w / 2) as f64;
        let snap = self.weather.snapshot();
        self.draw_clock(d, mid - 4.0, hf);
        self.draw_current(d, mid + 26.0, wf - d.t.pad as f64, snap.as_deref());
        self.draw_hourly(d, mid + 10.0, wf - d.t.pad as f64, hf, snap.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clocks_tick_never_becomes_the_weather_polls() {
        // The clock ticks every second; Open-Meteo must not be asked that often.
        let opts = |extra: &[(&str, i64)]| {
            let mut t = toml::Table::new();
            t.insert("interval".into(), 1.into());
            for (k, v) in extra {
                t.insert((*k).into(), (*v).into());
            }
            Opts(t)
        };
        let cw = ClockWeather::new(opts(&[]), None).unwrap();
        assert_eq!((cw.interval, cw.weather.interval), (1.0, 600.0));
        let cw = ClockWeather::new(opts(&[("weather_interval", 900)]), None).unwrap();
        assert_eq!((cw.interval, cw.weather.interval), (1.0, 900.0));
    }

    fn parse_opts(src: &str) -> Opts {
        Opts(toml::from_str(src).unwrap())
    }

    #[test]
    fn clock_renders_12h_24h_and_survives_invalid_strftime() {
        use crate::img::Image;
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        for cfg in ["", "ampm = false\nformat = \"%H:%M\"", "format = \"%Q\""] {
            let c = Clock::new(parse_opts(cfg)).unwrap();
            c.sample();
            let mut im = Image::rgb(320, 140, [0, 0, 0]);
            c.draw(&mut D::on(&mut im, false), 320, 140);
            assert!(im.data.iter().any(|&v| v > 0), "{cfg}");
        }
    }

    #[test]
    fn clock_weather_band_validates_integer_options() {
        for bad in [
            "style = \"band\"\nhours = -1",
            "style = \"band\"\ngap = -1",
            "style = \"band\"\ntime_size = 0",
            "style = \"band\"\nhilo_size = \"18\"",
        ] {
            assert!(ClockWeather::new(parse_opts(bad), None).is_err(), "{bad}");
        }
        assert!(ClockWeather::new(parse_opts("style = \"band\"\nhours = 3\ntime_size = 48"), None).is_ok());
    }

    #[test]
    fn clock_weather_align_time_matches_partner_baseline_and_size() {
        use crate::img::Image;
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        let time_opts = parse_opts(
            "arrangement = \"row\"\nshow = \"time\"\ndate_size = 28\ntime_size = 110\nampm_style = \"below\"",
        );
        let wx_opts = parse_opts(
            "arrangement = \"row\"\nshow = \"weather\"\nalign = \"time\"\nicon_left = true\nhilo_style = \"below\"\ntemp_size = 40",
        );
        let time_card = ClockWeather::new(time_opts.clone(), None).unwrap();
        let wx_card = ClockWeather::new(wx_opts, Some((time_opts, 315, 190))).unwrap();
        time_card.sample();
        wx_card.sample();
        let g = ClockWeather::row_time_geometry(&time_card.opts, &theme::current(), 301.0, 190.0);
        assert!(size_of(&g.time_f) > 50.0);
        let mut im_t = Image::rgb(315, 190, [0, 0, 0]);
        let mut im_w = Image::rgb(315, 190, [0, 0, 0]);
        time_card.draw(&mut D::on(&mut im_t, false), 315, 190);
        wx_card.draw(&mut D::on(&mut im_w, false), 315, 190);
        assert!(im_t.data.iter().any(|&v| v > 0));
        assert!(im_w.data.iter().any(|&v| v > 0));
    }

    #[test]
    fn clock_weather_sun_times_handles_polar_day() {
        let cw = ClockWeather::new(
            parse_opts("latitude = 85.0\nlongitude = 0.0\nsun = true"),
            None,
        )
        .unwrap();
        *cw.now.lock().unwrap() = chrono::NaiveDate::from_ymd_opt(2026, 6, 21)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        assert_eq!(cw.sun_times(), None);
    }

    #[test]
    fn weather_only_clock_uses_weather_interval_and_dense_respects_hours() {
        use crate::img::Image;
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        let wx = ClockWeather::new(parse_opts("show = \"weather\"\nweather_interval = 900"), None)
            .unwrap();
        assert_eq!(wx.interval(), 900.0);

        let full = ClockWeather::new(parse_opts("style = \"dense\"\nhours = 3"), None).unwrap();
        let zero = ClockWeather::new(parse_opts("style = \"dense\"\nhours = 0"), None).unwrap();
        full.sample();
        zero.sample();
        let mut im_full = Image::rgb(640, 110, [0, 0, 0]);
        let mut im_zero = Image::rgb(640, 110, [0, 0, 0]);
        full.draw(&mut D::on(&mut im_full, false), 640, 110);
        zero.draw(&mut D::on(&mut im_zero, false), 640, 110);
        assert!(im_full.diff_bbox(&im_zero).is_some());
    }
}
