//! Log lines in the Python logging format ("time LEVEL turzx: message") on stderr.

use std::sync::atomic::{AtomicBool, Ordering};

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub fn set_verbose(on: bool) {
    VERBOSE.store(on, Ordering::Relaxed);
}

fn format_record(now: chrono::DateTime<chrono::Local>, level: &str, msg: &str) -> String {
    format!(
        "{},{:03} {level} turzx: {msg}",
        now.format("%Y-%m-%d %H:%M:%S"),
        now.timestamp_subsec_millis()
    )
}

fn emit(level: &str, msg: &str) {
    eprintln!("{}", format_record(chrono::Local::now(), level, msg));
}

pub fn debug(msg: &str) {
    if VERBOSE.load(Ordering::Relaxed) {
        emit("DEBUG", msg);
    }
}

pub fn info(msg: &str) {
    emit("INFO", msg);
}

pub fn warning(msg: &str) {
    emit("WARNING", msg);
}

pub fn error(msg: &str) {
    emit("ERROR", msg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    #[test]
    fn log_formats_millis_and_toggles_verbose_flag() {
        let dt = Local.with_ymd_and_hms(2026, 12, 6, 9, 5, 4).unwrap()
            + chrono::Duration::milliseconds(7);
        assert_eq!(
            format_record(dt, "INFO", "hello"),
            "2026-12-06 09:05:04,007 INFO turzx: hello"
        );
        let prev = VERBOSE.load(Ordering::Relaxed);
        set_verbose(true);
        assert!(VERBOSE.load(Ordering::Relaxed));
        set_verbose(false);
        assert!(!VERBOSE.load(Ordering::Relaxed));
        set_verbose(prev);
    }
}
