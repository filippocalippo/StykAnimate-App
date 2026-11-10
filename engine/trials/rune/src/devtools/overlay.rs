//! The performance overlay over the stage, and the element inspector's outline and card.
//!
//! The overlay takes no input: a press goes to the stage under it. Its graph is the interface thread's last 120
//! turns, one bar each, as tall as the turn took (the dashed line is the refresh budget); a late turn is amber and a
//! freeze red. A freeze also shows a red banner for three seconds.

use super::on::words;
use crate::State;
use crate::ui::{LABEL, SMALL, c, msg};
use rune::shape::{LineCap, Shape};
use rune::{Color, El, canvas, col, el, row, text};
use std::hash::{Hash, Hasher};
use trial_shell::core::dev_extension::meter::Spread;
use trial_shell::core::i18n::Msg;
use trial_shell::look::Palette;

/// Bars in the graph, and the time its full height stands for.
const BARS: usize = 150;
const SCALE_MS: f32 = 50.0;
const GRAPH_H: f32 = 44.0;

fn spread(s: &Spread) -> String {
    if s.count == 0 { "—".to_string() } else { format!("p50 {:.1}  p95 {:.1}  p99 {:.1}  max {:.1} ms", s.p50, s.p95, s.p99, s.max) }
}

/// Input to picture, by input: only the kinds that happened.
fn inputs(s: &State, summary: &trial_shell::core::dev_extension::meter::Summary, p: &Palette) -> El {
    use trial_shell::core::dev_extension::meter::Input;
    let mut out = col().gap(1.0).child(text(words(s, "dev.overlay.input")).font(SMALL).color(c(p.text_3)));
    let mut any = false;
    for (input, spread) in Input::ALL.iter().zip(&summary.inputs) {
        if spread.count == 0 {
            continue;
        }
        any = true;
        out = out.child(row().gap(6.0).child(text(input.name()).font(SMALL).color(c(p.text_2)).w(40.0)).child(text(format!("p50 {:.0}  p95 {:.0}  max {:.0} ms  ({})", spread.p50, spread.p95, spread.max, spread.count)).font(LABEL).color(c(p.text_1))));
    }
    if !any {
        out = out.child(text("—").font(LABEL).color(c(p.text_1)));
    }
    out
}

fn line(label: String, value: String, p: &Palette) -> El {
    col().gap(1.0).child(text(label).font(SMALL).color(c(p.text_3))).child(text(value).font(LABEL).color(c(p.text_1)))
}

/// The overlay's card: the graph of the interface thread's turns and the numbers of the last refresh.
fn card(s: &State, banner: bool, p: &Palette) -> El {
    let d = &s.devtools;
    let summary = &d.summary;
    // The graph: one bar per turn, the newest at the right, and a mark under every late one, as one shape (bars
    // drawn as segments: one instance each, no element of their own).
    let turns: Vec<f32> = d.meter.turns().map(|t| t.ms).collect();
    let shown = &turns[turns.len().saturating_sub(BARS)..];
    let mut bars = Shape::new();
    let mut marks = Shape::new();
    for (i, ms) in shown.iter().enumerate() {
        let (late, freeze) = d.meter.judge(*ms);
        let h = ((ms / SCALE_MS).min(1.0) * GRAPH_H).max(1.0);
        let ink = if freeze { c(p.danger_strong) } else if late { c(p.warning_text) } else { c(p.accent) };
        let x = (BARS - shown.len() + i) as f32 * 2.0 + 0.75;
        bars = bars.line([x, GRAPH_H - h], [x, GRAPH_H], 1.5, LineCap::Butt, ink);
        if late {
            marks = marks.line([x, 0.0], [x, 3.0], 1.5, LineCap::Butt, if freeze { c(p.danger_strong) } else { c(p.warning_text) });
        }
    }
    let budget_y = GRAPH_H - (d.meter.budget / SCALE_MS).min(1.0) * GRAPH_H;
    bars = bars.line([0.0, budget_y + 0.5], [BARS as f32 * 2.0, budget_y + 0.5], 1.0, LineCap::Butt, c(p.text_3).alpha(0.6));
    let graph = el().key("dev-graph").size(BARS as f32 * 2.0, GRAPH_H).fill(c(p.surface_well)).radius(4.0).child(canvas(bars).absolute(0.0, 0.0).size(BARS as f32 * 2.0, GRAPH_H));
    let marks = el().key("dev-late-marks").size(BARS as f32 * 2.0, 3.0).child(canvas(marks).absolute(0.0, 0.0).size(BARS as f32 * 2.0, 3.0));

    let measures = d.measures.as_ref();
    let paint_last = measures.and_then(|m| m.paint_ms).map_or_else(String::new, |ms| format!("  last {ms:.1} ms"));
    let cache = measures.and_then(|m| m.frames).map_or_else(|| "—".to_string(), |f| format!("{} frames, {:.1} MiB, {} hits of {}", f.cached_frames, f.cached_bytes as f64 / 1048576.0, f.cache_hits, f.cache_hits + f.prepared));
    let mut card = col()
        .key("dev-overlay")
        .w(BARS as f32 * 2.0 + 24.0)
        .padding(12.0)
        .gap(6.0)
        .radius(12.0)
        .fill(c(p.surface_raised).alpha(0.94))
        .border(1.0, c(p.line_1))
        .child(row().gap(6.0).items_center().child(text(words(s, "dev.overlay.ui")).font(LABEL).color(c(p.text_2))).child(el().grow(1.0)).child(text(format!("budget {:.1} ms", d.meter.budget)).font(SMALL).color(c(p.text_3))))
        .child(col().gap(1.0).child(graph).child(marks))
        .child(line(words(s, "dev.overlay.ui"), spread(&summary.turns), p))
        .child(line(words(s, "dev.overlay.frame"), spread(&summary.intervals), p))
        .child(line(words(s, "dev.overlay.pictures"), msg(s, &Msg::new("dev.overlay.perSecond").with("value", format!("{:.0}", summary.pictures_per_second))), p))
        .child(line(words(s, "dev.overlay.latency"), spread(&summary.latency), p))
        .child(inputs(s, summary, p))
        .child(line(words(s, "dev.overlay.build"), spread(&d.build), p))
        .child(line(words(s, "dev.overlay.paint"), format!("{}{}", spread(&d.paint), paint_last), p))
        .child(line("Frame cache".to_string(), cache, p))
        .child(line(words(s, "dev.overlay.private"), msg(s, &Msg::new("dev.overlay.megabytes").with("value", format!("{:.0}", d.private_bytes as f64 / 1048576.0))), p))
        .child(text(format!("{}, {} dropped", msg(s, &Msg::new("dev.overlay.late").with("late", summary.late).with("freezes", summary.freezes)), summary.dropped)).font(SMALL).color(if summary.freezes > 0 { c(p.danger_text) } else if summary.late > 0 { c(p.warning_text) } else { c(p.text_3) }));
    // The freeze watchdog: the newest freeze, for three seconds.
    if let (true, Some((_, ms))) = (banner, summary.last_freeze) {
        card = card.child(row().key("dev-freeze").h(26.0).px(10.0).items_center().radius(13.0).fill(c(p.danger_strong)).child(text(msg(s, &Msg::new("dev.overlay.freeze").with("ms", format!("{ms:.0}")))).font(LABEL).color(c(p.on_danger))));
    }
    card
}

pub fn view(s: &State, p: &Palette) -> Vec<El> {
    let mut out = Vec::new();
    let dock = s.session.core().dock();
    let Some(stage) = dock.solution().stages.values().next().copied() else { return out };
    let d = &s.devtools;
    // The card changes only when its numbers are brought up to date (`overlay.refresh_hz`, ten a second): between
    // refreshes the view reuses it, so the tools cost the window nothing on the frames they do not change.
    let banner = d.summary.last_freeze.is_some_and(|(at, _)| d.now_ms() - at < 3000.0);
    let version = (d.serial, d.meter.budget.to_bits(), banner, crate::ui::look_key(s, p));
    let card = rune::memo::memo("dev-overlay-card", version, || card(s, banner, p).cache());
    out.push(el().key("dev-overlay-place").absolute(stage.x as f32 + 12.0, stage.y as f32 + 12.0).child(card));

    // The element inspector: the element under the pointer, outlined, and what it is.
    if d.inspector
        && let Some(info) = &d.inspected
    {
        let [x, y, w, h] = info.rect;
        out.push(el().key("dev-inspect-outline").absolute(x, y).size(w.max(1.0), h.max(1.0)).fill(c(p.accent).alpha(0.12)).border(1.5, c(p.accent)));
        let key = info.key.clone().unwrap_or_default();
        let changed = d.changes.get(&key).map_or(0, |(_, n)| *n);
        let mut about = col()
            .key("dev-inspect-card")
            .padding(10.0)
            .gap(3.0)
            .radius(10.0)
            .fill(c(p.surface_inverse))
            .child(text(key.clone()).font(LABEL).color(c(p.text_inverse)))
            .child(text(info.path.clone()).font(SMALL).color(c(p.text_inverse_2)).max_w(420.0).truncate())
            .child(text(format!("{}  {:.0}, {:.0}  {:.0} × {:.0}", info.role, x, y, w, h)).font(SMALL).color(c(p.text_inverse_2)))
            .child(text(format!("changed in {changed} of {} frames, view ran {} times", d.frames_seen, d.views.get())).font(SMALL).color(c(p.text_inverse_2)));
        if let Some(words) = info.text.as_ref().or(info.label.as_ref()) {
            about = about.child(text(words.chars().take(80).collect::<String>()).font(SMALL).color(c(p.text_inverse)));
        }
        let place_y = if y + h + 120.0 < s.window[1] { y + h + 6.0 } else { (y - 110.0).max(0.0) };
        out.push(el().key("dev-inspect-place").absolute(x.min(s.window[0] - 440.0).max(0.0), place_y).child(about));
    } else if d.inspector {
        out.push(el().key("dev-inspect-hint").absolute(s.window[0] / 2.0 - 140.0, 58.0).h(30.0).px(12.0).items_center().radius(15.0).fill(c(p.surface_inverse)).child(text("Element inspector: point at an element (Escape ends)").font(SMALL).color(c(p.text_inverse))));
    }
    out
}

/// What is under the pointer, and how often each keyed element changed: run after each frame while the inspector is
/// on (it reads the whole tree, so only then). Also writes the element tree when an export asked for it.
pub fn inspect(rt: &mut rune::Runtime<State>) {
    let elements = rt.elements();
    let pointer = rt.pointer();
    let d = &mut rt.state.devtools;
    if let Some(path) = d.dump_tree.take() {
        super::export::element_tree(&elements, path);
    }
    if !d.inspector {
        return;
    }
    d.frames_seen += 1;
    if d.changes.len() > 20_000 {
        d.changes.clear();
    }
    for info in &elements {
        let Some(key) = &info.key else { continue };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for v in info.rect {
            v.to_bits().hash(&mut hasher);
        }
        info.text.hash(&mut hasher);
        info.fill.r.to_bits().hash(&mut hasher);
        info.fill.a.to_bits().hash(&mut hasher);
        let hash = hasher.finish();
        let entry = d.changes.entry(key.clone()).or_insert((hash, 0));
        if entry.0 != hash {
            *entry = (hash, entry.1 + 1);
        }
    }
    // The innermost keyed element under the pointer, not one of the tools' own.
    d.inspected = pointer.and_then(|(px, py)| {
        elements
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| !k.starts_with("dev-")))
            .filter(|e| {
                let [x, y, w, h] = e.rect;
                px >= x && py >= y && px < x + w && py < y + h
            })
            .max_by_key(|e| e.path.matches('/').count())
            .cloned()
    });
    let _ = Color::TRANSPARENT;
}
