//! The developer tools: what the application is doing, drawn over it or docked in it.
//!
//! F12 or Ctrl+Shift+I turns them on and off (also the panel menu's Developer submenu): the performance overlay over
//! the stage and four docked panels (`dev.profiler`, `dev.logs`, `dev.state`, `dev.parameters`, panels of the docking
//! model like any other). Ctrl+Shift+C turns the element inspector on and off. While they are off nothing is
//! measured, sampled or drawn: the two hooks the frame loop calls return at once.
//!
//! - `overlay.rs`: the overlay over the stage, the element inspector's outline and card;
//! - `profiler.rs`, `logs.rs`, `state.rs`, `params.rs`: the panels;
//! - `export.rs`: every export to a file (the trace Perfetto opens, the log, the state, the element tree).
//!
//! A shipping build has none of this: without the `devtools` feature only the stubs at the bottom remain.

#[cfg(feature = "devtools")]
mod export;
#[cfg(feature = "devtools")]
mod logs;
#[cfg(feature = "devtools")]
mod overlay;
#[cfg(feature = "devtools")]
mod params;
#[cfg(feature = "devtools")]
mod profiler;
#[cfg(feature = "devtools")]
mod state;

#[cfg(feature = "devtools")]
pub use on::*;
#[cfg(not(feature = "devtools"))]
pub use off::*;

#[cfg(feature = "devtools")]
mod on {
    use super::{logs, params, profiler, state};
    use crate::State;
    use crate::ui::{BODY, c, msg};
    use rune::{El, Key, KeyEvent, Tx, text};
    use crate::shell::popup::{PopupItem, PopupMenu};
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use trial_shell::core::commands::Command;
    use trial_shell::core::dev_extension::meter::{Input, Meter, Spread, Summary};
    use trial_shell::core::dev_extension::{Event as DevEvent, Panel};
    use trial_shell::core::i18n::Msg;
    use trial_shell::look::Palette;

    /// Installs the trace clock: before any instrumented worker starts.
    pub fn initialize() {
        styk_devtools_engine::initialize();
    }

    /// What the tools keep between frames.
    pub struct Local {
        /// The tools are on: the overlay shows and every turn is measured.
        pub open: bool,
        /// The element inspector is on.
        pub inspector: bool,
        pub(super) meter: Meter,
        epoch: Instant,
        turn_start: Option<Instant>,
        turn_span: Option<styk_trace::Span>,
        /// The picture on show when last looked, and when the picture on its way was asked for (stage clock).
        shown: Option<trial_shell::core::stage::PaintKey>,
        asked: Option<f64>,
        /// When the overlay's numbers were last brought up to date, and the numbers.
        refreshed: Option<Instant>,
        /// Counts the overlay's refreshes: what the tools draw is built again only when it moves (`memo`).
        pub(super) serial: u64,
        sampled: Option<Instant>,
        pub(super) summary: Summary,
        pub(super) build: Spread,
        pub(super) paint: Spread,
        pub(super) private_bytes: usize,
        pub(super) measures: Option<trial_shell::core::stage::Measures>,
        /// The view's runs since the tools opened (a `Cell`: the view borrows the state).
        pub(super) views: std::cell::Cell<u64>,
        pub(super) inspected: Option<rune::ElementInfo>,
        pub(super) changes: HashMap<String, (u64, u32)>,
        pub(super) frames_seen: u64,
        pub(super) dump_tree: Option<std::path::PathBuf>,
        pub(super) notice_seen: Option<Instant>,
        /// The newest inputs (when the interface thread took them), in the tools' milliseconds, newest last.
        inputs: std::collections::VecDeque<f64>,
        input_seen: Option<Instant>,
        pub(super) message_seen: Option<u64>,
        pub profiler: profiler::Profiler,
        pub logs: logs::Logs,
        pub params: params::Params,
    }

    impl Default for Local {
        fn default() -> Local {
            Local {
                open: false,
                inspector: false,
                meter: Meter::default(),
                epoch: Instant::now(),
                turn_start: None,
                turn_span: None,
                shown: None,
                asked: None,
                refreshed: None,
                serial: 0,
                sampled: None,
                summary: Summary::default(),
                build: Spread::default(),
                paint: Spread::default(),
                private_bytes: 0,
                measures: None,
                views: std::cell::Cell::new(0),
                inspected: None,
                changes: HashMap::new(),
                frames_seen: 0,
                dump_tree: None,
                notice_seen: None,
                inputs: std::collections::VecDeque::new(),
                input_seen: None,
                message_seen: None,
                profiler: profiler::Profiler::default(),
                logs: logs::Logs::default(),
                params: params::Params::default(),
            }
        }
    }

    impl Local {
        pub(super) fn now_ms(&self) -> f64 {
            self.epoch.elapsed().as_secs_f64() * 1000.0
        }
    }

    /// The start of a turn of the interface thread (the frame loop's poll). Nothing while the tools are off.
    pub fn begin(s: &mut State) {
        if !s.devtools.open {
            return;
        }
        let now = Instant::now();
        // The turn starts with the first input it handles (input handlers run before the loop's poll).
        let mut start = now;
        if let Some(input) = rune::last_input()
            && s.devtools.input_seen != Some(input)
        {
            s.devtools.input_seen = Some(input);
            let at = input.duration_since(s.devtools.epoch).as_secs_f64() * 1000.0;
            if s.devtools.inputs.len() == 64 {
                s.devtools.inputs.pop_front();
            }
            s.devtools.inputs.push_back(at);
            start = start.min(input);
        }
        s.devtools.turn_start = Some(start);
        s.devtools.turn_span = Some(styk_trace::span!("ui.turn"));
    }

    /// What a new picture answers, from what changed in what it was painted for.
    fn answered(before: Option<&trial_shell::core::stage::PaintKey>, after: &trial_shell::core::stage::PaintKey) -> Input {
        let Some(before) = before else { return Input::Drag };
        if before.prepared.tick != after.prepared.tick {
            Input::Scrub
        } else if before.view.zoom != after.view.zoom {
            Input::Zoom
        } else if before.view.pan != after.view.pan {
            Input::Pan
        } else {
            Input::Drag
        }
    }

    /// A span around the frame's encoding, for the profiler.
    pub fn render_span(s: &State) -> Option<styk_trace::Span> {
        s.devtools.open.then(|| styk_trace::span!("ui.render"))
    }

    /// The end of a turn: its frame was encoded. Measures the turn, the stage's new picture, and (with the element
    /// inspector on) what is under the pointer.
    pub fn rendered(rt: &mut rune::Runtime<State>) {
        let s = &mut rt.state;
        if !s.devtools.open {
            return;
        }
        s.devtools.turn_span = None;
        let now = s.devtools.now_ms();
        let playing = s.session.core().timeline().playing();
        if let Some(start) = s.devtools.turn_start.take() {
            // Something moves: playback, a gesture, or input in the last 50 ms (a drag's samples).
            let continuous = s.session.animating() || s.session.core().dock().dragging() || s.devtools.inputs.back().is_some_and(|at| now - at < 50.0);
            s.devtools.meter.turn(now, start.elapsed().as_secs_f64() as f32 * 1000.0, continuous);
        }
        if let Some(measures) = s.session.stage().and_then(|stage| stage.measures()) {
            if let Some(shown) = measures.shown.as_ref().filter(|shown| Some(*shown) != s.devtools.shown.as_ref()) {
                let asked = s.devtools.asked.take();
                let latency = asked.map(|asked| (now - asked) as f32);
                // The input it answers: the newest one before its demand, within a second; none while playing.
                let kind = answered(s.devtools.shown.as_ref(), shown);
                let input = if playing && kind == Input::Scrub {
                    None
                } else {
                    let limit = asked.unwrap_or(now) + 1.0;
                    s.devtools.inputs.iter().rev().find(|at| **at <= limit).filter(|at| now - **at <= 1000.0).map(|at| (kind, (now - at) as f32))
                };
                s.devtools.meter.picture(now, latency, input);
                s.devtools.shown = Some(shown.clone());
            }
            if let Some(asked) = measures.asked {
                // The newest demand on its way, on the stage's clock: kept until its picture shows.
                s.devtools.asked = Some(now - (measures.now - asked));
            }
            s.devtools.measures = Some(measures);
        }
        if s.devtools.inspector || s.devtools.dump_tree.is_some() {
            super::overlay::inspect(rt);
        }
    }

    /// Turns the tools on or off: the overlay, and the four panels docked where the model puts them.
    pub fn toggle(s: &mut State) {
        let open = !s.devtools.open;
        s.devtools.open = open;
        s.devtools.meter.clear();
        s.devtools.refreshed = None;
        if !open {
            s.devtools.inspector = false;
            s.devtools.turn_span = None;
        }
        for panel in Panel::ALL {
            s.send(Command::Developer(DevEvent::Panel { panel, open }));
        }
        s.devtools.logs.push(logs::Level::Info, "devtools", if open { "Developer tools on" } else { "Developer tools off" }.to_string(), s.devtools.now_ms());
    }

    /// The overlay and the inspector, in painter order over the docked window.
    pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
        if !s.devtools.open {
            return Vec::new();
        }
        s.devtools.views.set(s.devtools.views.get() + 1);
        super::overlay::view(s, p)
    }

    /// A developer panel's body.
    pub fn panel(s: &State, kind: &str, body: El, p: &Palette) -> El {
        match kind {
            "dev.profiler" => profiler::view(s, body, p),
            "dev.logs" => logs::view(s, body, p),
            "dev.state" => state::view(s, body, p),
            "dev.parameters" => params::view(s, body, p),
            _ => body.center().child(text(kind.to_string()).font(BODY).color(c(p.text_3))),
        }
    }

    /// The Developer submenu of the panel menu.
    pub fn menu(s: &State) -> PopupMenu {
        let words = |key: &'static str| msg(s, &Msg::new(key));
        PopupMenu::new()
            .item(PopupItem::new("dev-toggle", words("dev.tools")).checked(s.devtools.open).key_equivalent("f12".parse().expect("a chord")))
            .item(PopupItem::new("dev-inspector", words("dev.inspector")).checked(s.devtools.inspector).key_equivalent("ctrl+shift+c".parse().expect("a chord")))
            .separator()
            .items(Panel::ALL.map(|panel| PopupItem::new(format!("dev-panel:{}", panel.id()), words(match panel {
                Panel::Profiler => "dev.profiler",
                Panel::Logs => "dev.logs",
                Panel::Parameters => "dev.parameters",
                Panel::State => "dev.state",
            }))))
    }

    /// A Developer menu item was picked.
    pub fn picked(s: &mut State, id: &str) {
        match id {
            "dev-toggle" => toggle(s),
            "dev-inspector" => inspector(s),
            other => {
                if let Some(panel) = other.strip_prefix("dev-panel:").and_then(Panel::from_kind) {
                    if !s.devtools.open {
                        s.devtools.open = true;
                        s.devtools.meter.clear();
                    }
                    s.send(Command::Developer(DevEvent::Panel { panel, open: true }));
                }
            }
        }
    }

    fn inspector(s: &mut State) {
        if !s.devtools.open {
            toggle(s);
        }
        s.devtools.inspector = !s.devtools.inspector;
        s.devtools.changes.clear();
        s.devtools.inspected = None;
    }

    /// This part's turn in the frame loop: the overlay's numbers at most ten times a second, the profiler's capture,
    /// the log's sources, the parameters' changes. True when the view must run again.
    pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
        let mut touched = params::poll(s);
        touched |= profiler::poll(s, tx);
        if !s.devtools.open {
            return touched;
        }
        logs::collect(s);
        let refresh = Duration::from_secs_f64(1.0 / s.devtools.params.refresh_hz());
        let due = s.devtools.refreshed.is_none_or(|at| at.elapsed() >= refresh);
        if due {
            s.devtools.refreshed = Some(Instant::now());
            s.devtools.serial += 1;
            let now = s.devtools.now_ms();
            s.devtools.meter.budget = s.devtools.params.budget_ms() as f32;
            s.devtools.meter.freeze = s.devtools.params.freeze_ms() as f32;
            s.devtools.summary = s.devtools.meter.summary(now);
            // What the workers measured (the trace's spans) and the memory in use: twice a second.
            if s.devtools.sampled.is_none_or(|at| at.elapsed() >= Duration::from_millis(500)) {
                s.devtools.sampled = Some(Instant::now());
                let (build, paint) = spans_of_last_second();
                s.devtools.build = build;
                s.devtools.paint = paint;
                s.devtools.private_bytes = styk_platform::diagnostics::private_bytes(None);
            }
            touched = true;
        }
        tx.wake_after(refresh);
        touched || s.devtools.inspector
    }

    /// The frame build and paint spans of the last second, from every thread's trace ring.
    fn spans_of_last_second() -> (Spread, Spread) {
        let mut build = Vec::new();
        let mut paint = Vec::new();
        for record in styk_trace::ring_snapshot(1.0) {
            if !matches!(record.kind, styk_trace::RecordKind::Span) {
                continue;
            }
            let ms = record.duration_ns as f32 / 1e6;
            match record.name {
                "frame.build" => build.push(ms),
                "stage.paint" => paint.push(ms),
                _ => {}
            }
        }
        (Spread::of(&mut build), Spread::of(&mut paint))
    }

    /// F12 and Ctrl+Shift+I turn the tools on and off, Ctrl+Shift+C the element inspector; a panel's own field keeps
    /// its keys. True when this part used the key.
    pub fn key(s: &mut State, event: &KeyEvent, _tx: &mut Tx) -> bool {
        let mods = event.mods;
        let is = |letter: char| match &event.key {
            Key::Command(c) => *c == letter,
            Key::Text(t) => mods.cmd && t.eq_ignore_ascii_case(&letter.to_string()),
            _ => false,
        };
        if matches!(event.key, Key::Function(12)) || (mods.shift && is('i')) {
            toggle(s);
            return true;
        }
        if mods.shift && is('c') {
            inspector(s);
            return true;
        }
        if s.devtools.inspector && matches!(event.key, Key::Escape) {
            s.devtools.inspector = false;
            return true;
        }
        logs::key(s, event)
    }

    /// The tools' words.
    pub(super) fn words(s: &State, key: &'static str) -> String {
        msg(s, &Msg::new(key))
    }

    #[allow(dead_code)]
    fn keep(_: Arc<()>) {}
}

#[cfg(not(feature = "devtools"))]
mod off {
    //! The shipping build: the hooks the frame loop calls, doing nothing.
    use crate::State;
    use rune::El;
    use crate::shell::popup::PopupMenu;
    use trial_shell::look::Palette;

    #[derive(Default)]
    pub struct Local {}
    pub fn initialize() {}
    pub fn begin(_s: &mut State) {}
    pub fn render_span(_s: &State) -> Option<()> {
        None
    }
    pub fn rendered(_rt: &mut rune::Runtime<State>) {}
    pub fn overlay(_s: &State, _p: &Palette) -> Vec<El> {
        Vec::new()
    }
    pub fn panel(_s: &State, _kind: &str, body: El, _p: &Palette) -> El {
        body
    }
    pub fn menu(_s: &State) -> PopupMenu {
        PopupMenu::new()
    }
    pub fn picked(_s: &mut State, _id: &str) {}
    pub fn poll(_s: &mut State, _tx: &mut rune::Tx) -> bool {
        false
    }
    pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
        false
    }
}
