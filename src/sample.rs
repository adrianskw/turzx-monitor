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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_timestamp_matches_fixed_preview_date() {
        assert_eq!(
            date().format("%Y-%m-%d %H:%M:%S").to_string(),
            "2026-09-23 10:08:00"
        );
        assert_eq!(GIB, 1_073_741_824.0);
        assert_eq!(crate::util::from_ts(now()), date());
    }
}
