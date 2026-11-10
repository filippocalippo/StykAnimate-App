//! The timeline: its header (the mode, Add frame, the transport, the time and the rate, the view tools, Auto key,
//! onion skins, audio and the More menu), the Advanced sheet (the layer list, the ruler, the rows of keys and
//! exposures, the playhead, the scrollbars) and Simple mode's frame cards, drawn from the core's timeline model.
//!
//! Everything a feature depends on is the core's (`styk_core::timeline`): selection, folds, Find layers, the zoom,
//! the scroll, every edit. What stays here is what the hand is doing (a drag, a hover, a field being typed in).
//! Rows are memoized by what they show, so a frame of playback rebuilds only the playhead and the time.

mod cards;
mod header;
mod sheet;

pub fn header(s: &State, p: &trial_shell::look::Palette) -> rune::El {
    profile::time("header", || header::header(s, p))
}

use crate::State;
use rune::{Key, KeyEvent, TextEdit, Tx};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::core::settings::TimelineMode;
use trial_shell::core::timeline::{Edit, Event, Modifiers, Payload};

/// `mm:ss:ff`, as today's readout (`app.mjs` `formatTime`).
pub fn timecode(tick: f64, fps: f64) -> String {
    let per = fps.round().max(1.0) as u64;
    let frame = tick.floor().max(0.0) as u64;
    let seconds = frame / per;
    format!("{:02}:{:02}:{:02}", seconds / 60, seconds % 60, frame % per)
}

pub fn words(s: &State, key: &'static str) -> String {
    crate::ui::msg(s, &Msg::new(key))
}

pub fn edit(s: &mut State, edit: Edit) {
    s.send(Command::Timeline(Event::Edit(edit)));
}

/// The sheet's size in points, from the docking model: the group that shows the timeline, less its header.
pub fn size(s: &State) -> Option<[f64; 2]> {
    let dock = s.session.core().dock();
    let group = dock.layout().groups().into_iter().find(|group| group.tabs.get(group.active).is_some_and(|tab| tab.kind == "timeline"))?;
    let rect = dock.solution().groups.get(&group.id)?;
    Some([rect.w, (rect.h - f64::from(crate::dock::HEADER)).max(0.0)])
}

/// `size` is the body's size in points: the core's geometry is told it, and answers which rows and frames fit.
pub fn body(s: &State, body: rune::El, size: [f32; 2], p: &trial_shell::look::Palette) -> rune::El {
    let model = s.session.core().timeline().model();
    profile::time("body", || if model.mode == TimelineMode::Simple { cards::body(s, body, size, p) } else { sheet::body(s, body, size, p) })
}

/// What the hand is doing in the sheet: none of it is a feature, all of it ends in a core command.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Gesture {
    #[default]
    None,
    /// The playhead follows the pointer over the ruler.
    Scrub,
    /// A range of cells grows from where the press began.
    Select,
    /// The selected keys follow the pointer: `by` frames, copied with Alt.
    Move { by: i64, copy: bool },
    /// A layer's row follows the pointer to `to`.
    Layer { id: String, to: Option<usize>, moved: bool },
    /// A playback range handle (`first` is its left one).
    Range { first: bool },
    /// The zoom slider.
    Zoom,
    /// A scrollbar's thumb (`vertical`), grabbed `grab` points from its start.
    Bar { vertical: bool, grab: f32 },
    /// A card's duration bar: the frames it will hold.
    Hold { index: usize, frames: u32 },
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {
    /// The cell under the pointer: the display row and the frame.
    pub hover: Option<(usize, u32)>,
    pub gesture: Gesture,
    /// The keyboard is the timeline's (the last press was in it).
    pub focused: bool,
    /// A layer's name being typed in place, and which layer.
    pub rename: TextEdit,
    pub renaming: Option<String>,
    /// Find layers: open, and its words.
    pub search: TextEdit,
    pub searching: bool,
    /// The rate and Go to frame, typed in the header.
    pub fps: TextEdit,
    pub fps_open: bool,
    pub goto: TextEdit,
    pub goto_open: bool,
    /// The audio lane is open under the rows.
    pub audio: bool,
    /// The card under the pointer in Simple mode.
    pub card_hover: Option<usize>,
    pub follow: Follow,
}

/// What follows the playhead on every frame without the view running: the playhead's line and tab, the cell the sheet
/// selects while nothing is chosen, the frame number on the tab and the time read-out. Playback and a scrub move the
/// playhead on every frame; only these move with it (docs/native/performance.md).
pub struct Follow {
    /// How far the playhead moved, in points, from the frame the view placed it at.
    pub offset: rune::Live<[f32; 2]>,
    pub number: rune::LiveText,
    pub readout: rune::LiveText,
    /// The frame the view placed the playhead at.
    placed: std::cell::Cell<f64>,
    /// What the last turn set: the frame, where it was placed and the width of a frame.
    set: std::cell::Cell<[f64; 3]>,
}

impl Default for Follow {
    fn default() -> Follow {
        Follow { offset: rune::Live::new([0.0, 0.0]), number: rune::LiveText::new("1"), readout: rune::LiveText::new("00:00:00"), placed: std::cell::Cell::new(0.0), set: std::cell::Cell::new([f64::NAN; 3]) }
    }
}

/// The frame the playhead is on.
fn frame(model: &trial_shell::core::timeline::Model) -> f64 {
    model.tick.floor().max(0.0)
}

/// Whether the view leaves the playhead to [`Follow`]: in the Advanced sheet without onion skins (whose markers hang on
/// the playhead) nothing else it draws depends on the frame on show.
pub fn follows(model: &trial_shell::core::timeline::Model) -> bool {
    model.mode == TimelineMode::Advanced && !model.onion.on
}

/// What of the playhead the view draws itself: whether it is in view, and how many digits its tab holds.
pub fn playhead_key(model: &trial_shell::core::timeline::Model) -> (bool, usize) {
    let g = &model.geometry;
    let x = g.label_width + (frame(model) + 0.5) * g.tick_width - g.scroll_x;
    (x >= g.label_width - 1.0 && x <= g.width, (frame(model) as i64 + 1).to_string().len())
}

/// Whether two models draw the same once the playhead is left to [`Follow`]: equal but for the frame on show, the
/// transport's count of frames shown and Simple mode's card under the playhead. Copies only on a turn where those differ.
pub fn same_but_playhead(seen: &trial_shell::core::timeline::Model, now: &trial_shell::core::timeline::Model) -> bool {
    if seen.tick == now.tick && seen.transport == now.transport && seen.current_card == now.current_card {
        return seen == now;
    }
    let mut now = now.clone();
    now.tick = seen.tick;
    now.transport.shown_frames = seen.transport.shown_frames;
    now.transport.measured_fps = seen.transport.measured_fps;
    now.current_card = seen.current_card.clone();
    *seen == now
}

/// The view placed the playhead at the frame on show.
pub fn placed(s: &State) {
    let model = s.session.core().timeline().model();
    let follow = &s.timeline_ui.follow;
    follow.placed.set(frame(model));
    follow.set.set([f64::NAN; 3]);
    follow.offset.set([0.0, 0.0]);
    follow.number.set((frame(model) as i64 + 1).to_string());
    follow.readout.set(timecode(model.tick, model.fps));
}

/// Every turn, and after an input that moved the playhead: what follows it is moved to the frame on show.
pub fn follow(s: &State) {
    let model = s.session.core().timeline().model();
    let follow = &s.timeline_ui.follow;
    let now = [frame(model), follow.placed.get(), model.geometry.tick_width];
    if follow.set.replace(now) == now {
        return;
    }
    follow.offset.set([((frame(model) - follow.placed.get()) * model.geometry.tick_width) as f32, 0.0]);
    follow.number.set((frame(model) as i64 + 1).to_string());
    follow.readout.set(timecode(model.tick, model.fps));
}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(s: &mut State, _tx: &mut Tx) -> bool {
    let mut touched = false;
    // Find layers: the words go to the core as they are typed.
    if s.timeline_ui.searching {
        let words = s.timeline_ui.search.text.clone();
        if words != s.session.core().timeline().model().filter {
            edit(s, Edit::Filter(words));
            touched = true;
        }
    }
    // A layer the core opened for its name (a new layer) gets the field.
    let wanted = s.session.core().timeline().model().renaming.clone();
    if wanted != s.timeline_ui.renaming {
        if let Some(id) = &wanted {
            let name = s.session.core().timeline().model().layers.iter().find(|row| &row.id == id).map(|row| crate::ui::label(s, &row.name));
            if let Some(name) = name {
                let mut field = TextEdit::new(name);
                field.anchor = 0;
                field.focus = field.text.len();
                field.focused = true;
                s.timeline_ui.rename = field;
                s.timeline_ui.renaming = wanted;
                touched = true;
            }
        } else {
            s.timeline_ui.renaming = None;
            touched = true;
        }
    }
    touched
}

/// A key nobody above took. True when this part used it. The timeline's own shortcuts come from the core's
/// registry, in the timeline's scope while the timeline has the keyboard.
pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let ui = &s.timeline_ui;
    if ui.renaming.is_some() || ui.fps_open || ui.goto_open || (ui.searching && ui.search.focused) {
        if event.key == Key::Escape {
            close_fields(s);
            return true;
        }
        return false;
    }
    let mods = event.mods;
    if mods.cmd && matches!(event.key, Key::Command('f')) {
        s.timeline_ui.searching = true;
        s.timeline_ui.search.focused = true;
        return true;
    }
    if !s.timeline_ui.focused {
        return false;
    }
    let advanced = s.session.core().timeline().model().mode == TimelineMode::Advanced;
    match &event.key {
        Key::Function(2) if advanced => {
            if let Some(id) = s.session.core().view_state().layers().last().cloned() {
                edit(s, Edit::Rename(Some(id)));
            }
            return true;
        }
        Key::Delete | Key::Backspace if advanced => {
            s.run(CommandId::ClearKeys);
            return true;
        }
        Key::Delete | Key::Backspace => {
            s.run(CommandId::DeleteFrame);
            return true;
        }
        Key::Command('a') => {
            s.run(CommandId::SelectAll);
            return true;
        }
        Key::Escape => {
            s.run(CommandId::Cancel);
            return true;
        }
        _ => {}
    }
    let Some(chord) = chord(event, tx) else { return false };
    use trial_shell::core::shortcuts::{Platform, Scope, resolve};
    let scope = if advanced { Scope::Timeline } else { Scope::Simple };
    let Some(activation) = resolve(&chord, &[scope], Platform::Control, true) else { return false };
    let id = activation.command;
    if id.info().owner != trial_shell::core::commands::Owner::Timeline {
        return false;
    }
    // Inside the timeline, the arrows move between cells (the timeline's own navigation, past the end too).
    let payload = Payload::Modifiers(Modifiers { extend: activation.shift, toggle: false });
    match id {
        CommandId::Play | CommandId::PlayPan | CommandId::ToggleOnion | CommandId::ToggleAutoKey | CommandId::ToggleLoop => s.run(id),
        CommandId::AddFrame | CommandId::ExtendKeyframe | CommandId::DeleteFrame | CommandId::InsertBlankKey | CommandId::InsertCopiedKey | CommandId::RemoveFrames | CommandId::ClearKeys => s.run(id),
        _ => s.timeline(id, payload),
    }
    true
}

/// Rune's key as the registry names it (`KeyA`, `Comma`, `F7`, `ArrowUp`), with its modifiers.
fn chord(event: &KeyEvent, tx: &Tx) -> Option<trial_shell::core::text_entry::Chord> {
    let mods = event.mods;
    let code = match &event.key {
        Key::Left => "ArrowLeft".to_string(),
        Key::Right => "ArrowRight".to_string(),
        Key::Up => "ArrowUp".to_string(),
        Key::Down => "ArrowDown".to_string(),
        Key::Home => "Home".to_string(),
        Key::End => "End".to_string(),
        Key::Function(n) => format!("F{n}"),
        Key::Text(_) | Key::Command(_) if tx.physical_key().is_some() => format!("{:?}", tx.physical_key()?),
        Key::Text(text) => match text.chars().next()?.to_ascii_lowercase() {
            c @ 'a'..='z' => format!("Key{}", c.to_ascii_uppercase()),
            c @ '0'..='9' => format!("Digit{c}"),
            ',' | '<' => "Comma".into(),
            '.' | '>' => "Period".into(),
            ' ' => "Space".into(),
            _ => return None,
        },
        Key::Command(c) => match c.to_ascii_lowercase() {
            c @ 'a'..='z' => format!("Key{}", c.to_ascii_uppercase()),
            ',' => "Comma".into(),
            '.' => "Period".into(),
            _ => return None,
        },
        _ => return None,
    };
    Some(trial_shell::core::text_entry::Chord { key: code, ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, meta: mods.logo, alt_graph: false })
}

pub fn close_fields(s: &mut State) {
    if s.timeline_ui.renaming.is_some() {
        edit(s, Edit::Rename(None));
    }
    s.timeline_ui.renaming = None;
    s.timeline_ui.fps_open = false;
    s.timeline_ui.goto_open = false;
    if s.timeline_ui.searching && s.timeline_ui.search.text.is_empty() {
        s.timeline_ui.searching = false;
    }
    s.timeline_ui.search.focused = false;
}

/// `STYK_TIMELINE_PROFILE=1`: what building the timeline's view costs on the interface thread, printed every 240 builds
/// (the median, the 95th percentile and the slowest, in milliseconds).
pub mod profile {
    use std::cell::RefCell;
    use std::time::Instant;
    thread_local! {
        static SAMPLES: RefCell<std::collections::HashMap<&'static str, Vec<f64>>> = RefCell::new(Default::default());
        static ON: bool = std::env::var_os("STYK_TIMELINE_PROFILE").is_some();
    }
    pub fn time<T>(part: &'static str, build: impl FnOnce() -> T) -> T {
        if !ON.with(|on| *on) {
            return build();
        }
        let start = Instant::now();
        let out = build();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        SAMPLES.with_borrow_mut(|all| {
            let samples = all.entry(part).or_default();
            samples.push(ms);
            if samples.len() == 240 {
                samples.sort_by(f64::total_cmp);
                eprintln!("timeline {part}: 240 builds, median {:.3} ms, p95 {:.3} ms, max {:.3} ms", samples[120], samples[228], samples[239]);
                samples.clear();
            }
        });
        out
    }
}
