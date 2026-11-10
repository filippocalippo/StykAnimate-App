//! `STYK_TIMING=1`: when the window drew its first frame, when the first picture of a project showed, and how long each
//! tab switch took to its picture, in milliseconds from the start of the process. Nothing is measured otherwise.

use crate::State;
use std::sync::OnceLock;
use std::time::Instant;

pub fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("STYK_TIMING").is_some())
}

#[derive(Default)]
pub struct Local {
    first_frame: bool,
    first_picture: bool,
    front: Option<u64>,
    switched: Option<Instant>,
}

/// The compositor drew a frame.
pub fn frame(s: &mut State) {
    if on() && !s.shell.timing.first_frame {
        s.shell.timing.first_frame = true;
        eprintln!("timing: first frame {:.0} ms", start().elapsed().as_secs_f64() * 1000.0);
    }
}

/// A turn of the loop: a picture on show, a project come to the front.
pub fn poll(s: &mut State) {
    if !on() {
        return;
    }
    let front = s.session.core().documents.active().map(|document| document.id().get());
    if front != s.shell.timing.front {
        if s.shell.timing.front.is_some() {
            s.shell.timing.switched = Some(Instant::now());
        }
        s.shell.timing.front = front;
    }
    let ready = s.session.stage().is_some_and(|stage| stage.shown_tick().is_some());
    if ready && !s.shell.timing.first_picture {
        s.shell.timing.first_picture = true;
        eprintln!("timing: first picture {:.0} ms", start().elapsed().as_secs_f64() * 1000.0);
    }
    if ready && let Some(since) = s.shell.timing.switched.take() {
        eprintln!("timing: tab switch to its picture {:.1} ms", since.elapsed().as_secs_f64() * 1000.0);
    }
}

/// A step of starting up, with `STYK_TIMING=1`: when it happened, in milliseconds from the start of the process.
pub fn mark(step: &str) {
    if on() {
        eprintln!("timing: {step} {:.0} ms", start().elapsed().as_secs_f64() * 1000.0);
    }
}
