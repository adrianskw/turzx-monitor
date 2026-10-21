//! Fixed data for reproducible layout previews (each widget's `sample()` uses these).

use chrono::{NaiveDate, NaiveDateTime};

pub const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// 2026-09-23 10:08, local time.
pub fn date() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 9, 23)
        .unwrap()
        .and_hms_opt(10, 8, 0)
        .unwrap()
}

pub fn now() -> f64 {
    crate::util::local_ts(&date())
}
