//! Logcat: the panic hook's reports and wgpu's warnings and errors, under the tag `styk`.

use std::ffi::{c_char, c_int, CString};

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

const INFO: c_int = 4;
const WARN: c_int = 5;
const ERROR: c_int = 6;
/// Logcat cuts a line at about 4 KiB: longer text (a backtrace) is written in pieces at line breaks.
const PIECE: usize = 3000;

fn write(priority: c_int, text: &str) {
    let mut piece = String::new();
    for line in text.lines() {
        if !piece.is_empty() && piece.len() + line.len() + 1 > PIECE {
            write_piece(priority, &piece);
            piece.clear();
        }
        if !piece.is_empty() {
            piece.push('\n');
        }
        piece.push_str(&line[..line.len().min(PIECE)]);
    }
    if !piece.is_empty() {
        write_piece(priority, &piece);
    }
}

fn write_piece(priority: c_int, text: &str) {
    let text = CString::new(text.replace('\0', " ")).expect("no NUL is left");
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        __android_log_write(priority, c"styk".as_ptr(), text.as_ptr());
    }
}

/// The panic hook's writer.
pub fn panic(text: &str) {
    write(ERROR, text);
}

pub fn warn(text: &str) {
    write(WARN, text);
}

struct Logger;

impl ::log::Log for Logger {
    fn enabled(&self, metadata: &::log::Metadata) -> bool {
        metadata.level() <= ::log::Level::Warn
    }

    fn log(&self, record: &::log::Record) {
        if self.enabled(record.metadata()) {
            let priority = if record.level() == ::log::Level::Error { ERROR } else { WARN };
            write(priority, &format!("{}: {}", record.target(), record.args()));
        }
    }

    fn flush(&self) {}
}

static LOGGER: Logger = Logger;

/// Sends warnings and errors of the `log` crate (wgpu's among them) to logcat.
pub fn install() {
    if ::log::set_logger(&LOGGER).is_ok() {
        ::log::set_max_level(::log::LevelFilter::Warn);
    }
    write(INFO, concat!("styk-android ", env!("CARGO_PKG_VERSION"), " loaded"));
}
