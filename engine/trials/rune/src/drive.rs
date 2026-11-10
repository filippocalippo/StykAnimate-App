//! `STYK_DRIVE=1`: the real window drives itself through a fixed scenario, for measuring it (docs/native/performance.md).
//!
//! The pointer, the wheel and the clicks go in through Rune's own input calls, the ones a window's events become, so a
//! measurement needs nobody at the computer and never touches the person's pointer or keyboard. Opened on a project
//! (`STYK_FILE`, `STYK_FRAME=30`), in the layout with the developer tools on: two seconds after the first picture the
//! tools open, then it seeks, scrubs the ruler, pans the stage with the wheel, drags a figure by its handle, plays three
//! seconds and rests, then quits. Each frame's line in the turn log (`STYK_TURN_LOG`) carries the phase, and every
//! input that a picture answers carries, on the frame its picture shows, the time from the input to that frame.

use crate::State;
use std::time::Instant;
use trial_shell::core::stage::PaintKey;

/// The phases, in order: their names in the log are their numbers.
pub const PHASES: [&str; 8] = ["open", "devtools", "seek", "scrub", "pan", "drag", "play", "rest"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// The timeline's frame: answered by a picture of that frame.
    Frame,
    /// The stage's view: answered by a picture painted at that view.
    View,
    /// A figure moved: answered by the next new picture.
    Picture,
}

/// An input whose picture has not shown yet.
struct Waiting {
    at: Instant,
    kind: Kind,
    /// What answers it, read on the frame after it went in (when Rune has handled it).
    target: Option<(f64, [f64; 2], Option<PaintKey>)>,
}

#[derive(Default)]
pub struct Drive {
    started: Option<Instant>,
    /// The scenario's clock starts with the first picture on show.
    from: Option<Instant>,
    done: Vec<u32>,
    waiting: Vec<Waiting>,
}

pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("STYK_DRIVE").is_some())
}

/// After a frame was encoded: notes the inputs its picture answers, then puts in the inputs now due. True while the
/// scenario runs (the window keeps drawing).
pub fn step(rt: &mut rune::Runtime<State>) -> bool {
    if !on() {
        return false;
    }
    let now = Instant::now();
    let stage = rt.state.session.stage();
    let measures = stage.as_ref().and_then(|stage| stage.measures());
    let shown = measures.as_ref().and_then(|measures| measures.shown.clone());
    let tick = rt.state.session.core().timeline().model().tick.floor();
    let view = stage.as_ref().and_then(|stage| stage.view()).map(|view| view.pan).unwrap_or([0.0; 2]);
    // The inputs that went in on the last frame were handled on this one: what answers them is known now.
    for waiting in rt.state.drive.waiting.iter_mut().filter(|waiting| waiting.target.is_none()) {
        waiting.target = Some((tick, view, shown.clone()));
    }
    // An input is answered on the frame whose picture matches it.
    let mut answered = Vec::new();
    rt.state.drive.waiting.retain(|waiting| {
        let Some((tick, view, before)) = &waiting.target else { return true };
        let Some(shown) = &shown else { return true };
        let done = match waiting.kind {
            Kind::Frame => shown.prepared.tick == *tick,
            Kind::View => (shown.view.pan[0] - view[0]).abs() < 0.01 && (shown.view.pan[1] - view[1]).abs() < 0.01,
            Kind::Picture => before.as_ref() != Some(shown),
        };
        if done {
            answered.push((waiting.kind, waiting.at, now.duration_since(waiting.at).as_secs_f64() * 1000.0));
        }
        !done
    });
    // Older inputs of a kind whose newer input was answered were never shown on their own (a newer picture replaced
    // theirs): they are not counted.
    for (kind, at, _) in &answered {
        rt.state.drive.waiting.retain(|waiting| waiting.kind != *kind || waiting.at > *at);
    }
    let answered: Vec<f64> = answered.into_iter().map(|(_, _, ms)| ms).collect();
    if let Some(slowest) = answered.into_iter().reduce(f64::max) {
        crate::perf::value("picture_ms", slowest);
    }
    let drive = &mut rt.state.drive;
    let started = *drive.started.get_or_insert(now);
    if drive.from.is_none() && shown.is_some() {
        drive.from = Some(now);
    }
    let Some(from) = drive.from else {
        crate::perf::value("phase", 0.0);
        return now.duration_since(started).as_secs_f64() < 60.0;
    };
    let t = now.duration_since(from).as_secs_f64();
    // The scenario, in seconds from the first picture: (from, to, phase).
    let phase = match t {
        t if t < 2.0 => 0,
        t if t < 3.5 => 1,
        t if t < 5.0 => 2,
        t if t < 7.5 => 3,
        t if t < 10.0 => 4,
        t if t < 13.5 => 5,
        t if t < 17.5 => 6,
        t if t < 20.0 => 7,
        _ => {
            crate::perf::frame();
            if std::env::var_os("STYK_DRIVE_GPU_REPORT").is_some() {
                report_gpu();
            }
            std::process::exit(0);
        }
    };
    crate::perf::value("phase", phase as f64);
    let due = |drive: &mut Drive, id: u32, at: f64| -> bool {
        if t < at || drive.done.contains(&id) {
            return false;
        }
        drive.done.push(id);
        true
    };
    if phase == 1 && due(&mut rt.state.drive, 1, 2.0) {
        crate::devtools::toggle(&mut rt.state);
    }
    // A click on the ruler at frame 30.
    if due(&mut rt.state.drive, 2, 3.6) {
        press(rt, 641.0, 668.0);
    }
    if due(&mut rt.state.drive, 3, 3.65) {
        rt.pointer_up(641.0, 668.0);
    }
    // The ruler scrubbed from frame 6 to 52 in two seconds, one pointer sample a frame.
    if phase == 3 && (5.2..7.2).contains(&t) {
        if due(&mut rt.state.drive, 4, 5.2) {
            press(rt, 300.0, 668.0);
        } else {
            rt.pointer_move(300.0 + 650.0 * ((t - 5.2) / 2.0) as f32, 668.0);
            wait(&mut rt.state, now, Kind::Frame);
        }
    }
    if due(&mut rt.state.drive, 5, 7.2) {
        rt.pointer_up(950.0, 668.0);
    }
    // The stage panned by the wheel, a step a frame, back and forth.
    if phase == 4 && (7.6..9.6).contains(&t) {
        let step = ((t - 7.6) * 60.0) as u32;
        rt.pointer_move(520.0, 250.0);
        rt.wheel_event(rune::WheelEvent::new(if step % 40 < 20 { 6.0 } else { -6.0 }, 0.0).at(520.0, 250.0).precise(true));
        wait(&mut rt.state, now, Kind::View);
    }
    // Back to frame 30, then a figure dragged by its handle for two seconds.
    if due(&mut rt.state.drive, 6, 10.0) {
        press(rt, 641.0, 668.0);
    }
    if due(&mut rt.state.drive, 7, 10.05) {
        rt.pointer_up(641.0, 668.0);
    }
    if phase == 5 && (11.0..13.0).contains(&t) {
        if due(&mut rt.state.drive, 8, 11.0) {
            press(rt, 360.0, 525.0);
        } else {
            let k = ((t - 11.0) / 2.0) as f32;
            rt.pointer_move(360.0 + 160.0 * k, 525.0 - 60.0 * k);
            wait(&mut rt.state, now, Kind::Picture);
        }
    }
    if due(&mut rt.state.drive, 9, 13.0) {
        rt.pointer_up(520.0, 465.0);
    }
    // Play three seconds.
    for (id, at, down) in [(10, 13.5, true), (11, 13.55, false), (12, 16.6, true), (13, 16.65, false)] {
        if due(&mut rt.state.drive, id, at) {
            if down {
                press(rt, 378.0, 632.0);
            } else {
                rt.pointer_up(378.0, 632.0);
            }
        }
    }
    true
}

fn press(rt: &mut rune::Runtime<State>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
}

fn wait(s: &mut State, at: Instant, kind: Kind) {
    // One measured input at a time per kind is enough; the newest replaces an older one not yet answered.
    s.drive.waiting.retain(|waiting| waiting.kind != kind || waiting.target.is_some());
    s.drive.waiting.push(Waiting { at, kind, target: None });
}

/// `STYK_DRIVE_GPU_REPORT=1`: what the GPU allocator holds when the scenario ends, largest first, by name (stderr).
fn report_gpu() {
    let Some(device) = DEVICE.get() else { return };
    let Some(report) = device.generate_allocator_report() else { eprintln!("gpu: no allocator report"); return };
    let mut by: std::collections::HashMap<String, (u64, usize)> = std::collections::HashMap::new();
    for allocation in &report.allocations {
        let entry = by.entry(allocation.name.clone()).or_default();
        entry.0 += allocation.size;
        entry.1 += 1;
    }
    let mut rows: Vec<_> = by.into_iter().collect();
    rows.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    eprintln!("gpu: allocated {:.1} MiB in {} blocks of {:.1} MiB reserved", report.total_allocated_bytes as f64 / 1048576.0, report.blocks.len(), report.total_reserved_bytes as f64 / 1048576.0);
    for (name, (bytes, count)) in rows.into_iter().take(15) {
        eprintln!("gpu: {:>8.1} MiB  {count:>5}  {name}", bytes as f64 / 1048576.0);
    }
}

/// The window's device, for the report.
pub static DEVICE: std::sync::OnceLock<wgpu::Device> = std::sync::OnceLock::new();
