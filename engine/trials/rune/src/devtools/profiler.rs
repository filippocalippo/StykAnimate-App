//! The profiler: records every thread's spans for a few seconds (the devtools engine's bounded capture drain), then
//! shows a flame view per thread, the slowest spans and each span name's spread. The capture exports to a trace
//! Perfetto opens. Reading the capture runs on a worker; nothing here waits.

use super::logs::Level;
use super::on::words;
use crate::State;
use crate::ui::{LABEL, SMALL, TITLE, c, ic, msg};
use rune::{Color, El, ScrollSpec, Tx, col, el, row, text};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use styk_devtools_engine::capture::Capture;
use styk_devtools_engine::drain::Drain;
use styk_devtools_engine::profile::{Profile, analyse};
use trial_shell::core::i18n::Msg;
use trial_shell::look::Palette;

/// Spans read from one capture, and the slowest listed.
const READ: usize = 200_000;
const SLOWEST: usize = 15;
/// Bars drawn in the flame view: the rest are narrower than a point and merge into their neighbours.
const BARS: usize = 2_500;

#[derive(Default)]
pub struct Profiler {
    drain: Option<Drain>,
    pub since: Option<Instant>,
    stopping: bool,
    analysing: Option<Receiver<(Arc<Capture>, Profile)>>,
    pub capture: Option<Arc<Capture>>,
    pub profile: Option<Arc<Profile>>,
    pub error: Option<String>,
}

fn start(s: &mut State) {
    let cap = s.devtools.params.capture_bytes();
    let clock: Arc<dyn styk_services::clock::Clock> = Arc::new(styk_platform::clock::SystemClock::new());
    match Drain::start(&styk_platform::spawn::ThreadSpawner, clock, cap) {
        Ok(drain) => {
            let p = &mut s.devtools.profiler;
            p.drain = Some(drain);
            p.since = Some(Instant::now());
            p.stopping = false;
            p.error = None;
            let now = s.devtools.now_ms();
            s.devtools.logs.push(Level::Info, "profiler", format!("Capture started ({} MiB at most)", cap >> 20), now);
        }
        Err(error) => s.devtools.profiler.error = Some(error),
    }
}

fn stop(s: &mut State) {
    if let Some(drain) = &s.devtools.profiler.drain {
        drain.stop();
        s.devtools.profiler.stopping = true;
    }
}

/// Stops a capture past its length, takes a finished one and hands it to a worker to read.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let seconds = s.devtools.params.capture_seconds();
    let p = &mut s.devtools.profiler;
    let mut touched = false;
    if let (Some(since), false) = (p.since, p.stopping)
        && p.drain.is_some()
    {
        if since.elapsed().as_secs_f64() >= seconds {
            stop(s);
            touched = true;
        } else {
            // The recording's seconds count on the panel.
            tx.wake_after(Duration::from_millis(250));
            touched = true;
        }
    }
    let p = &mut s.devtools.profiler;
    if p.stopping
        && let Some(drain) = &p.drain
    {
        match drain.take() {
            Some(Ok(capture)) => {
                p.drain = None;
                p.stopping = false;
                p.since = None;
                let capture = Arc::new(capture);
                p.capture = Some(capture.clone());
                let (send, receive) = channel();
                p.analysing = Some(receive);
                let waker = s.waker.clone();
                std::thread::Builder::new()
                    .name("devtools-profile".into())
                    .spawn(move || {
                        let profile = analyse(&capture, READ, SLOWEST);
                        let _ = send.send((capture, profile));
                        waker.wake();
                    })
                    .ok();
                touched = true;
            }
            Some(Err(error)) => {
                p.drain = None;
                p.stopping = false;
                p.since = None;
                p.error = Some(error);
                touched = true;
            }
            // The drain finishes within its next pass (100 ms at most).
            None => tx.wake_after(Duration::from_millis(50)),
        }
    }
    let p = &mut s.devtools.profiler;
    if let Some(receive) = &p.analysing
        && let Ok((capture, profile)) = receive.try_recv()
    {
        p.analysing = None;
        let line = format!("Capture read: {} threads, {} span names, {:.1} MiB{}", profile.threads.len(), profile.named.len(), capture.bytes() as f64 / 1048576.0, if profile.truncated { ", truncated" } else { "" });
        p.profile = Some(Arc::new(profile));
        let now = s.devtools.now_ms();
        s.devtools.logs.push(Level::Info, "profiler", line, now);
        touched = true;
    }
    touched
}

/// A pill button with an icon; quiet when `enabled` is false.
pub fn button(key: &str, glyph: &str, words: &str, enabled: bool, p: &Palette) -> El {
    let ink = if enabled { c(p.text_1) } else { c(p.text_disabled) };
    let mut b = row().key(key.to_string()).h(30.0).px(12.0).gap(6.0).items_center().radius(15.0).fill(c(p.control_soft)).child(ic(glyph, 14.0, ink)).child(text(words.to_string()).font(LABEL).color(ink));
    if enabled {
        b = b.hover(c(p.control_soft_hover));
    }
    b
}

fn colour(name: &str, p: &Palette) -> Color {
    let hash = name.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    let tints = [p.accent, p.tint_time, p.tint_library, p.tint_draw, p.tint_fx, p.tint_select, p.success_text, p.warning_text];
    c(tints[(hash as usize) % tints.len()])
}

pub fn view(s: &State, body: El, p: &Palette) -> El {
    // Built again only when the capture, its reading or the recording's tenth of a second changes: a capture read can
    // be thousands of bars, never rebuilt on a frame that did not change it.
    let pr = &s.devtools.profiler;
    let tenths = pr.since.map(|since| (since.elapsed().as_secs_f64() * 10.0) as u64);
    let version = (
        pr.profile.as_ref().map(|profile| Arc::as_ptr(profile) as usize),
        pr.capture.as_ref().map(|capture| Arc::as_ptr(capture) as usize),
        (pr.drain.is_some(), pr.stopping, pr.analysing.is_some(), tenths),
        pr.error.as_deref(),
        s.window[0].to_bits(),
        crate::ui::look_key(s, p),
    );
    body.child(rune::memo::memo("dev-profiler-content", version, || content(s, p)))
}

fn content(s: &State, p: &Palette) -> El {
    let pr = &s.devtools.profiler;
    let recording = pr.drain.is_some();
    let status = if let Some(since) = pr.since.filter(|_| !pr.stopping) {
        format!("{} {:.1} s", words(s, "dev.profiler.recording"), since.elapsed().as_secs_f64())
    } else if pr.stopping {
        words(s, "dev.profiler.stopping")
    } else if pr.analysing.is_some() {
        words(s, "dev.profiler.analysing")
    } else if let Some(capture) = &pr.capture {
        format!("{}  {}", words(s, "dev.profiler.stopped"), msg(s, &Msg::new("dev.profiler.size").with("bytes", capture.bytes())))
    } else {
        words(s, "dev.profiler.idle")
    };
    let mut content = col().w_full().gap(10.0).padding(12.0);
    content = content.child(
        row().gap(8.0).items_center()
            .child(button("dev-capture-start", "play", &words(s, "dev.start"), !recording, p).on_press(move |s: &mut State| if s.devtools.profiler.drain.is_none() { start(s) }))
            .child(button("dev-capture-stop", "stop", &words(s, "dev.stop"), recording && !pr.stopping, p).on_press(|s: &mut State| stop(s)))
            .child(button("dev-capture-export", "export", &words(s, "dev.export"), pr.capture.is_some(), p).on_press_tx(|s: &mut State, tx: &mut Tx| super::export::trace(s, tx))),
    );
    content = content.child(text(status).font(LABEL).color(if recording { c(p.danger_text) } else { c(p.text_2) }));
    if let Some(error) = &pr.error {
        content = content.child(text(error.clone()).font(SMALL).color(c(p.danger_text)));
    }
    let Some(profile) = &pr.profile else {
        content = content.child(text(words(s, "dev.profiler.noSummary")).font(SMALL).color(c(p.text_3)));
        return content.key("dev-profiler-scroll").absolute(0.0, 0.0).w_full().h_full().scroll(ScrollSpec { stick_bottom: false });
    };
    // The flame view: each thread a band of lanes, a span a bar from its start to its end.
    let width = (s.window[0] * 0.5).max(300.0);
    let span_us = (profile.end - profile.start).max(1.0);
    let per_point = span_us / f64::from(width);
    content = content.child(text(format!("{} ({:.0} ms)", words(s, "dev.profiler.threads"), span_us / 1000.0)).font(TITLE).color(c(p.text_1)));
    let mut drawn = 0;
    for thread in &profile.threads {
        let lanes = f32::from(thread.depth) + 1.0;
        let mut band = el().w(width).h(lanes * 14.0).fill(c(p.surface_well)).radius(4.0).clip_rounded(4.0);
        let mut last_end = vec![f64::NEG_INFINITY; usize::from(thread.depth) + 1];
        for span in &thread.spans {
            if drawn >= BARS {
                break;
            }
            let x = (span.start - profile.start) / per_point;
            let w = span.duration / per_point;
            let lane = usize::from(span.depth);
            // Narrower than half a point and touching the previous bar of its lane: it merges into it.
            if w < 0.5 && x < last_end[lane] + 0.5 {
                continue;
            }
            last_end[lane] = x + w.max(1.0);
            drawn += 1;
            band = band.child(el().absolute(x as f32, f32::from(span.depth) * 14.0).size((w as f32).max(1.0), 13.0).fill(colour(&span.name, p)).help(format!("{}  {:.3} ms", span.name, span.duration / 1000.0)));
        }
        content = content.child(col().gap(3.0).child(text(format!("{}  ({} spans)", thread.name, thread.spans.len())).font(SMALL).color(c(p.text_2))).child(band));
    }
    if profile.truncated {
        content = content.child(text(words(s, "dev.profiler.truncated")).font(SMALL).color(c(p.warning_text)));
    }
    // The slowest spans, then every name's spread.
    content = content.child(text(words(s, "dev.profiler.slowest")).font(TITLE).color(c(p.text_1)));
    let thread_name = |id: u32| profile.threads.iter().find(|t| t.id == id).map_or_else(|| id.to_string(), |t| t.name.clone());
    for span in &profile.slowest {
        content = content.child(
            row().gap(10.0).w_full()
                .child(el().size(8.0, 8.0).radius(4.0).fill(colour(&span.name, p)))
                .child(text(span.name.clone()).font(SMALL).color(c(p.text_1)).w(170.0).truncate())
                .child(text(thread_name(span.thread)).font(SMALL).color(c(p.text_3)).w(140.0).truncate())
                .child(text(format!("{:.3} ms", span.duration / 1000.0)).font(SMALL).color(c(p.text_1))),
        );
    }
    content = content.child(text(words(s, "dev.profiler.byName")).font(TITLE).color(c(p.text_1)));
    content = content.child(
        row().gap(10.0)
            .child(text("").w(178.0))
            .children([words(s, "dev.stat.n"), words(s, "dev.stat.mean"), words(s, "dev.stat.p95"), words(s, "dev.stat.max"), "Total".to_string()].map(|h| text(h).font(SMALL).color(c(p.text_3)).w(64.0))),
    );
    for named in profile.named.iter().take(40) {
        content = content.child(
            row().gap(10.0)
                .child(text(named.name.clone()).font(SMALL).color(c(p.text_1)).w(178.0).truncate())
                .child(text(named.count.to_string()).font(SMALL).color(c(p.text_2)).w(64.0))
                .children([named.mean, named.p95, named.max, named.total].map(|us| text(format!("{:.3}", us / 1000.0)).font(SMALL).color(c(p.text_2)).w(64.0))),
        );
    }
    content.key("dev-profiler-scroll").absolute(0.0, 0.0).w_full().h_full().scroll(ScrollSpec { stick_bottom: false })
}
