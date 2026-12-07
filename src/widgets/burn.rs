//! Token burn in one line: rolling tokens/min and today's running total (from agentlog).

use std::any::Any;
use std::sync::Mutex;

use crate::agentlog::{self, MAX_RATE_MINUTES};
use crate::theme::{D, bold, human_count, regular};
use crate::widget::{Opts, Widget, interval};

pub const FIRE: &str = "\u{F0238}";
pub const SIGMA: &str = "\u{F04A0}";

#[derive(Default)]
struct State {
    rate: f64,
    total_today: i64,
    cache_hit: Option<f64>,
}

pub struct Burn {
    opts: Opts,
    interval: f64,
    rate_minutes: f64,
    state: Mutex<State>,
}

/// A `*_minutes` option for a rolling window, if in (0, MAX_RATE_MINUTES].
pub fn minutes(opts: &Opts, key: &str, default: f64) -> Option<f64> {
    opts.try_num(key, default)
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0 && *v <= MAX_RATE_MINUTES)
}

impl Burn {
    pub fn new(opts: Opts) -> Result<Burn, String> {
        let rate_minutes = minutes(&opts, "rate_minutes", 5.0)
            .ok_or_else(|| format!("rate_minutes must be between 0 and {MAX_RATE_MINUTES}"))?;
        Ok(Burn {
            interval: interval(&opts, 5.0)?,
            opts,
            rate_minutes,
            state: Mutex::new(State::default()),
        })
    }
}

impl Widget for Burn {
    fn kind(&self) -> &'static str {
        "burn"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        let log = agentlog::shared();
        log.refresh();
        let state = State {
            rate: log.rate(self.rate_minutes), // rolling average over rate_minutes
            total_today: log.total_today(),    // running sum since midnight
            cache_hit: log.cache_hit(self.rate_minutes), // rolling, same window as the rate
        };
        *self.state.lock().unwrap() = state;
    }

    fn sample(&self) {
        *self.state.lock().unwrap() = State {
            rate: 18_500.0,
            total_today: 3_400_000,
            cache_hit: Some(96.0),
        };
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        d.card(w, h, None);
        let s = self.state.lock().unwrap();
        let (big, icon_f, unit_f) = (bold(28.0), regular(26.0), bold(16.0));
        let (w, h) = (w as f64, h as f64);
        let y = (h - 34.0) / 2.0;
        let t = d.t.clone();
        // values right-aligned to fixed 5-char fields ("99.9K" / "99.9M") so neighbours never shift
        let num_w = big.length("99.9K");
        let x = t.pad as f64;
        d.text(x, y + 2.0, FIRE, &icon_f, t.orange);
        d.text_right(x + 30.0 + num_w, y, &human_count(s.rate), &big, t.text);
        let unit_end = x + 36.0 + num_w + unit_f.length("/min");
        d.text(x + 36.0 + num_w, y + 12.0, "/min", &unit_f, t.muted);
        let right = w - t.pad as f64;
        if self.opts.truthy("cache_ring", false) {
            // rolling cache hit rate, between rate and total
            let sigma_x = right - num_w - 32.0;
            d.ring(
                (unit_end + sigma_x) / 2.0,
                h / 2.0,
                12.0,
                4.0,
                s.cache_hit,
                t.cache_color(s.cache_hit),
            );
        }
        d.text_right(right, y, &human_count(s.total_today as f64), &big, t.text);
        d.text(right - num_w - 32.0, y + 2.0, SIGMA, &icon_f, t.magenta);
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
    fn burn_validates_rate_minutes_and_renders_with_and_without_cache_ring() {
        for bad in [
            "rate_minutes = 0",
            "rate_minutes = -1",
            "rate_minutes = 1441",
            "rate_minutes = nan",
            "rate_minutes = true",
        ] {
            assert!(Burn::new(opts(bad)).is_err(), "{bad}");
        }
        assert!(Burn::new(opts("rate_minutes = 1440")).is_ok());

        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        let plain = Burn::new(opts("cache_ring = false")).unwrap();
        let ringed = Burn::new(opts("cache_ring = true")).unwrap();
        plain.sample();
        ringed.sample();

        let mut im_plain = Image::rgb(300, 60, [0, 0, 0]);
        let mut im_ringed = Image::rgb(300, 60, [0, 0, 0]);
        plain.draw(&mut D::on(&mut im_plain, false), 300, 60);
        ringed.draw(&mut D::on(&mut im_ringed, false), 300, 60);
        assert!(im_plain.diff_bbox(&im_ringed).is_some());
    }
}
