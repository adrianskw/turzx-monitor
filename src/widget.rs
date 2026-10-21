//! Widget trait and layout options.
//!
//! A widget owns one rectangle of the screen. The app calls `update()` every
//! `next_delay()` seconds on a worker thread (so slow network/subprocess calls never stall
//! the screen), then `draw()` on the main thread with a fresh image the size of the
//! widget's box. Only pixels that actually changed get sent. Widgets keep their data
//! behind a lock that `update()` holds only to store new readings.

use std::any::Any;

use crate::theme::D;

/// A widget's options: its [[widget]] table from the layout, minus type/box/frame.
#[derive(Clone, Debug, Default)]
pub struct Opts(pub toml::Table);

impl Opts {
    pub fn get(&self, k: &str) -> Option<&toml::Value> {
        self.0.get(k)
    }

    /// A number (int or float), else the default.
    pub fn num(&self, k: &str, default: f64) -> f64 {
        self.try_num(k, default).unwrap_or(default)
    }

    /// Python float(): ints, floats and numeric strings; bools are rejected.
    pub fn try_num(&self, k: &str, default: f64) -> Result<f64, String> {
        match self.get(k) {
            None => Ok(default),
            Some(toml::Value::Integer(i)) => Ok(*i as f64),
            Some(toml::Value::Float(f)) => Ok(*f),
            Some(toml::Value::String(s)) => s
                .trim()
                .parse()
                .map_err(|_| format!("{k} must be a number")),
            Some(_) => Err(format!("{k} must be a number")),
        }
    }

    /// Python int(): truncates floats.
    pub fn int(&self, k: &str, default: i64) -> i64 {
        match self.get(k) {
            Some(toml::Value::Integer(i)) => *i,
            Some(toml::Value::Float(f)) => f.trunc() as i64,
            Some(toml::Value::String(s)) => s.trim().parse().unwrap_or(default),
            _ => default,
        }
    }

    /// Python truthiness of options.get(k, default).
    pub fn truthy(&self, k: &str, default: bool) -> bool {
        match self.get(k) {
            None => default,
            Some(toml::Value::Boolean(b)) => *b,
            Some(toml::Value::Integer(i)) => *i != 0,
            Some(toml::Value::Float(f)) => *f != 0.0,
            Some(toml::Value::String(s)) => !s.is_empty(),
            Some(toml::Value::Array(a)) => !a.is_empty(),
            Some(toml::Value::Table(t)) => !t.is_empty(),
            Some(_) => true,
        }
    }

    pub fn str_or<'a>(&'a self, k: &str, default: &'a str) -> &'a str {
        self.get(k).and_then(|v| v.as_str()).unwrap_or(default)
    }

    pub fn str(&self, k: &str) -> Option<&str> {
        self.get(k).and_then(|v| v.as_str())
    }

    /// options.get(k) == value
    pub fn is(&self, k: &str, value: &str) -> bool {
        self.str(k) == Some(value)
    }
}

/// The `interval` option, validated, else the widget's default.
pub fn interval(opts: &Opts, default: f64) -> Result<f64, String> {
    let err = || "interval must be a positive finite number".to_string();
    let v = match opts.get("interval") {
        None => default,
        Some(toml::Value::Boolean(_)) => return Err(err()),
        Some(_) => opts.try_num("interval", default).map_err(|_| err())?,
    };
    if !v.is_finite() || v <= 0.0 {
        return Err(err());
    }
    Ok(v)
}

/// The `smooth` option in samples (seconds / interval; 0 disables smoothing).
pub fn smooth(
    opts: &Opts,
    key: &str,
    interval: f64,
    default_seconds: f64,
) -> Result<usize, String> {
    let err = || format!("{key} must be a finite number >= 0 seconds");
    let seconds = match opts.get(key) {
        None => default_seconds,
        Some(toml::Value::Boolean(_)) => return Err(err()),
        Some(_) => opts.try_num(key, default_seconds).map_err(|_| err())?,
    };
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(err());
    }
    Ok(crate::theme::smooth_samples(seconds, interval))
}

pub trait Widget: Send + Sync + Any {
    fn kind(&self) -> &'static str;

    /// Seconds between update() calls (the `interval` option, else the widget's default).
    fn interval(&self) -> f64;

    /// Seconds until the next update(); e.g. sooner after an error.
    fn next_delay(&self) -> f64 {
        self.interval()
    }

    /// Fetch data. Runs on a worker thread.
    fn update(&self) {}

    /// Fetch data for a one-shot render; composite widgets may wait for their sources.
    fn update_once(&self) {
        self.update()
    }

    fn draw(&self, d: &mut D, w: i32, h: i32);

    /// Seconds between redraws for animation (None: only after update).
    fn frame_interval(&self) -> Option<f64> {
        None
    }

    /// Wall-clock time of the next animation redraw.
    fn next_frame(&self, now: f64) -> f64 {
        let fi = self.frame_interval().unwrap_or(1.0);
        ((now / fi).floor() + 1.0) * fi
    }

    /// Fill with fixed sample data for reproducible previews.
    fn sample(&self);

    /// The last 60 s of utilization samples (CPU/GPU), for widgets that show them too.
    fn history(&self) -> Option<Vec<f64>> {
        None
    }

    fn as_any(&self) -> &dyn Any;
}
