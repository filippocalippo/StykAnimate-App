//! `STYK_TURN_LOG=<file>`: where the interface thread's own time goes, one JSON line per drawn frame: the turn's
//! parts in milliseconds (the core's turn, each part's poll, the change check, the stage's prepare, the handles'
//! upload, Rune's encoding) beside Rune's own phases (`RUNE_FRAME_LOG`, with the `frame-profile` feature). With that
//! feature the times are the thread's CPU time, so other programs taking the cores do not count; without it, wall
//! time. Nothing is measured or written without the variable. docs/native/performance.md.

use std::cell::RefCell;
use std::io::Write;


struct Log {
    out: std::io::BufWriter<std::fs::File>,
    parts: Vec<(&'static str, f64)>,
    frame: u64,
    /// The newest input already counted.
    input: Option<std::time::Instant>,
    /// When this frame's turn began (the loop's poll).
    began: Option<std::time::Instant>,
    /// When the process's private bytes were last read (twice a second).
    sampled: Option<std::time::Instant>,
}

thread_local! {
    static LOG: RefCell<Option<Log>> = RefCell::new(std::env::var_os("STYK_TURN_LOG").and_then(|path| {
        let file = std::fs::File::create(path).ok()?;
        Some(Log { out: std::io::BufWriter::new(file), parts: Vec::new(), frame: 0, input: None, began: None, sampled: None })
    }));
}

pub fn on() -> bool {
    LOG.with_borrow(Option::is_some)
}

/// Runs `work`, adding its time to `part` of this frame's line.
pub fn time<T>(part: &'static str, work: impl FnOnce() -> T) -> T {
    if !on() {
        return work();
    }
    let start = now_ms();
    let out = work();
    let ms = now_ms() - start;
    LOG.with_borrow_mut(|log| {
        if let Some(log) = log {
            match log.parts.iter_mut().find(|(name, _)| *name == part) {
                Some((_, total)) => *total += ms,
                None => log.parts.push((part, ms)),
            }
        }
    });
    out
}

/// The frame was encoded: its line is written.
pub fn frame() {
    LOG.with_borrow_mut(|log| {
        let Some(log) = log else { return };
        // When the frame was encoded (ms since the program started) and, when an input arrived since the last frame, how
        // long ago the newest did: its wait for this frame, its handling and the encoding (the screen adds the queue of
        // presented frames and the scan-out).
        let now = std::time::Instant::now();
        let mut line = format!("{{\"k\":{},\"t\":{:.3}", log.frame, now.duration_since(crate::shell::timing::start()).as_secs_f64() * 1000.0);
        // The whole turn on the interface thread, wall time: from the poll to the end of the frame's encoding.
        if let Some(began) = log.began.take() {
            line.push_str(&format!(",\"turn\":{:.3}", now.duration_since(began).as_secs_f64() * 1000.0));
        }
        if let Some(input) = rune::last_input()
            && log.input != Some(input)
        {
            log.input = Some(input);
            line.push_str(&format!(",\"input\":{:.3}", now.duration_since(input).as_secs_f64() * 1000.0));
        }
        // The process's private memory, twice a second (MiB).
        if log.sampled.is_none_or(|at| now.duration_since(at).as_millis() >= 500) {
            log.sampled = Some(now);
            line.push_str(&format!(",\"private_mib\":{:.1}", styk_platform::diagnostics::private_bytes(None) as f64 / 1048576.0));
        }
        for (name, ms) in log.parts.drain(..) {
            line.push_str(&format!(",\"{name}\":{ms:.4}"));
        }
        line.push('}');
        let _ = writeln!(log.out, "{line}");
        let _ = log.out.flush();
        log.frame += 1;
    });
}

/// The start of a part timed across a closure that cannot be wrapped (a borrow that outlives it).
pub fn start() -> Option<f64> {
    on().then(now_ms)
}

/// The end of a part `start` began.
pub fn stop(part: &'static str, started: Option<f64>) {
    if let Some(started) = started {
        time(part, || ());
        LOG.with_borrow_mut(|log| {
            if let Some(log) = log
                && let Some((_, total)) = log.parts.iter_mut().find(|(name, _)| *name == part)
            {
                *total += now_ms() - started;
            }
        });
    }
}

/// The clock parts are timed on: the thread's CPU time with `frame-profile`, else wall time.
fn now_ms() -> f64 {
    #[cfg(feature = "frame-profile")]
    return rune::thread_cpu_ms();
    #[cfg(not(feature = "frame-profile"))]
    {
        static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        EPOCH.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

/// The loop's poll began a turn.
pub fn begin() {
    LOG.with_borrow_mut(|log| {
        if let Some(log) = log {
            log.began = Some(std::time::Instant::now());
        }
    });
}

/// Records `value` under `part` in this frame's line (the last one recorded wins): what the frame showed.
pub fn value(part: &'static str, value: f64) {
    LOG.with_borrow_mut(|log| {
        if let Some(log) = log {
            match log.parts.iter_mut().find(|(name, _)| *name == part) {
                Some((_, slot)) => *slot = value,
                None => log.parts.push((part, value)),
            }
        }
    });
}
