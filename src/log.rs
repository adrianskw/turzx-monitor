//! Log lines in the Python logging format ("time LEVEL turzx: message") on stderr.

use std::sync::atomic::{AtomicBool, Ordering};

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub fn set_verbose(on: bool) {
    VERBOSE.store(on, Ordering::Relaxed);
}

fn emit(level: &str, msg: &str) {
    let now = chrono::Local::now();
    eprintln!(
        "{},{:03} {level} turzx: {msg}",
        now.format("%Y-%m-%d %H:%M:%S"),
        now.timestamp_subsec_millis()
    );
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
