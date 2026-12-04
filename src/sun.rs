//! Sun elevation from latitude/longitude and time, for day/night screen brightness.
//!
//! A low-precision solar position (about 0.1° over this century, far more than a
//! brightness fade needs), computed locally so it works with no network.

/// Python's `%` on floats: the result takes the divisor's sign.
fn pymod(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r != 0.0 && (r < 0.0) != (b < 0.0) {
        r + b
    } else {
        r
    }
}

/// Degrees of the sun above the horizon (negative below) at unix time `ts`.
pub fn elevation(lat: f64, lon: f64, ts: f64) -> f64 {
    let n = ts / 86400.0 + 2440587.5 - 2451545.0; // days since J2000.0
    let mean_lon = pymod(280.460 + 0.9856474 * n, 360.0);
    let anomaly = pymod(357.528 + 0.9856003 * n, 360.0).to_radians();
    let ecl_lon = (mean_lon + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
    let obliquity = (23.439 - 0.0000004 * n).to_radians();
    let ra = (obliquity.cos() * ecl_lon.sin()).atan2(ecl_lon.cos());
    let dec = (obliquity.sin() * ecl_lon.sin()).clamp(-1.0, 1.0).asin();
    let sidereal = pymod(280.46061837 + 360.98564736629 * n + lon, 360.0).to_radians();
    let hour_angle = sidereal - ra;
    let lat = lat.to_radians();
    (lat.sin() * dec.sin() + lat.cos() * dec.cos() * hour_angle.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees()
}

/// Brightness for this moment: `night` with the sun below -6° (end of civil twilight),
/// `day` above 6°, and a linear fade in between.
pub fn level(lat: f64, lon: f64, ts: f64, day: i64, night: i64) -> i64 {
    let (low, high) = (-6.0, 6.0);
    let k = (elevation(lat, lon, ts) - low) / (high - low);
    (night as f64 + (day - night) as f64 * k.clamp(0.0, 1.0)).round_ties_even() as i64
}

/// Sunrises and sunsets between unix times `start` and `end`, as (time, is_sunrise), in
/// order. The horizon -0.833° is the standard rise/set altitude (refraction + disc).
pub fn events(lat: f64, lon: f64, start: f64, end: f64) -> Vec<(f64, bool)> {
    let horizon = -0.833;
    let step = 600.0;
    let mut found = Vec::new();
    let mut at = start;
    let mut above = elevation(lat, lon, start) > horizon;
    while at < end {
        let nxt = end.min(at + step);
        let now_above = elevation(lat, lon, nxt) > horizon;
        if now_above != above {
            let (mut lo, mut hi) = (at, nxt);
            for _ in 0..20 {
                // bisect to well under a second
                let mid = (lo + hi) / 2.0;
                if (elevation(lat, lon, mid) > horizon) == above {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            found.push(((lo + hi) / 2.0, now_above));
        }
        at = nxt;
        above = now_above;
    }
    found
}
