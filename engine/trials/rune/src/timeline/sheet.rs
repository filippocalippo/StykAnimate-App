//! The Advanced sheet (`layer-timeline.mjs`, `timeline-rows.mjs`, `features/timeline.css`): the layer list with its
//! header, the ruler, a row of exposures and keys per layer, the selection and the hovered cell, the end of the
//! animation, the playhead, the playback range and the onion range on the ruler, and the scrollbars.
//!
//! Cost: each row's keys and exposures are one vector shape, memoized by the row's version, the frames in view, the
//! zoom and its share of the selection and hover; the rows sit in containers moved by the scroll, so scrolling and
//! playing rebuild nothing but what came into view, the ruler's numbers and the playhead.
//!
//! The shapes are drawn every frame, so they are made of what draws cheapest: rectangles, bars and dots are analytic
//! segments (one instance each, no tessellation), never filled polygons, which Rune ear-clips into triangles on every
//! frame. A visible sheet of 3 rows by 85 frames went from about 9,000 instances to under 800
//! (docs/native/performance.md).

use super::{Gesture, edit, words};
use crate::State;
use crate::ui::{BODY, LABEL, SMALL, c, ic};
use rune::shape::{LineCap, Path, Shape};
use rune::{Color, Drag, El, Phase as DragPhase, PointerEvent, TextEdit, Tx, WheelEvent, canvas, el, memo, row, text, text_input};
use crate::shell::popup::{OpenMenu as _, PopupItem, PopupMenu};
use std::ops::Range;
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::core::timeline::{Edit, Event, Layer, Modifiers, Payload, Phase, RowKind, Selection};
use trial_shell::look::Palette;

/// The scrollbars' target (`.sheet-scroll::-webkit-scrollbar`), with a 6 pt thumb inside a 4 pt border.
const BAR: f32 = 14.0;

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    Path::new()
        .move_to([x + r, y])
        .line_to([x + w - r, y])
        .quad_to([x + w, y], [x + w, y + r])
        .line_to([x + w, y + h - r])
        .quad_to([x + w, y + h], [x + w - r, y + h])
        .line_to([x + r, y + h])
        .quad_to([x, y + h], [x, y + h - r])
        .line_to([x, y + r])
        .quad_to([x, y], [x + r, y])
        .close()
}

/// A filled rectangle as one butt segment along its long side: one instance, no triangles.
fn block(shape: Shape, x: f32, y: f32, w: f32, h: f32, color: Color) -> Shape {
    if w <= 0.0 || h <= 0.0 {
        return shape;
    }
    if w >= h {
        shape.line([x, y + h / 2.0], [x + w, y + h / 2.0], h, LineCap::Butt, color)
    } else {
        shape.line([x + w / 2.0, y], [x + w / 2.0, y + h], w, LineCap::Butt, color)
    }
}

/// A filled disc: a round segment of no length.
fn disc(shape: Shape, cx: f32, cy: f32, r: f32, color: Color) -> Shape {
    shape.line([cx, cy], [cx, cy], r * 2.0, LineCap::Round, color)
}

/// A rounded rectangle of corner radius `r`, as one capsule when the radius is half its short side, else two capsules
/// and the band between them (they overlap, so `color` must be opaque: see `over`).
fn bar(shape: Shape, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) -> Shape {
    if w <= 0.0 || h <= 0.0 {
        return shape;
    }
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r < 0.01 {
        return block(shape, x, y, w, h, color);
    }
    if r >= w / 2.0 - 0.01 {
        // Taller than wide, rounded all the way: a vertical capsule.
        return shape.line([x + w / 2.0, y + w / 2.0], [x + w / 2.0, (y + h - w / 2.0).max(y + w / 2.0)], w, LineCap::Round, color);
    }
    if r >= h / 2.0 - 0.01 {
        return shape.line([x + h / 2.0, y + h / 2.0], [(x + w - h / 2.0).max(x + h / 2.0), y + h / 2.0], h, LineCap::Round, color);
    }
    shape
        .line([x + r, y + r], [x + w - r, y + r], r * 2.0, LineCap::Round, color)
        .line([x + r, y + h - r], [x + w - r, y + h - r], r * 2.0, LineCap::Round, color)
        .line([x, y + h / 2.0], [x + w, y + h / 2.0], h - r * 2.0, LineCap::Butt, color)
}

/// `top` laid over the opaque `under` as the window blends (premultiplied, in sRGB-encoded values): the same pixels as
/// drawing the translucent `top`, edges included, from an opaque colour that overlapping pieces cannot darken.
fn over(top: trial_shell::look::Rgba, under: trial_shell::look::Rgba) -> Color {
    let a = top.a.clamp(0.0, 1.0);
    let mix = |t: u8, u: u8| (a * f32::from(t) + (1.0 - a) * f32::from(u)).round().clamp(0.0, 255.0) as u8;
    c(trial_shell::look::Rgba::new(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b), under.a))
}

fn with_alpha(color: Color, a: f32) -> Color {
    Color { a: color.a * a, ..color }
}

/// Where a row's bars sit: inset from the lane so neighbouring rows never touch (`_cellBox`).
fn cell_box(size: f32) -> (f32, f32) {
    let inset = if size <= 24.0 { 4.0 } else if size >= 36.0 { (size * 0.17).round() } else { 5.0 };
    (inset, size - inset * 2.0)
}

/// What one row's lane shows, so a row whose look did not change is not drawn again.
#[derive(Hash)]
struct LaneKey {
    version: u64,
    ticks: (u32, u32),
    step: u32,
    size: u32,
    selected: Option<(usize, usize)>,
    hover: Option<u32>,
    moving: Option<i64>,
    total: u32,
}

/// A row's exposures, seams, selection, keys and hovered cell, as `_paintRow` draws them, in absolute frame
/// coordinates (the container is moved by the scroll): what lies under the selection, and what lies over it (the keys,
/// the hovered cell, a lock's veil). The cell selected while nothing is chosen follows the playhead between the two
/// (`cell`).
fn lane(layer: &Layer, size: f32, step: f32, ticks: Range<u32>, selected: Option<(usize, usize)>, hover: Option<u32>, total: u32, p: &Palette) -> (Shape, Shape) {
    let mut shape = Shape::new();
    let lo = ticks.start as f32 * step - 8.0;
    let hi = (ticks.end + 1) as f32 * step + 8.0;
    // A hairline under every lane.
    shape = block(shape, lo, size - 1.0, hi - lo, 1.0, c(p.sheet_lane));
    if layer.folder {
        return (shape, Shape::new());
    }
    let (top, height) = cell_box(size);
    let color = match layer.kind {
        RowKind::Camera => c(p.sheet_camera_accent),
        RowKind::Scene => c(p.sheet_scene_accent),
        _ => c(p.sheet_ink),
    };
    // One rounded bar from each key to the next: neutral for a hold, the time violet for a tween, a dashed outline
    // for a blank span; seams inside it count its frames once a frame is 10 points wide.
    for e in &layer.exposures {
        let x0 = e.tick as f32 * step + 1.0;
        let x1 = e.end as f32 * step - 1.0;
        if x1 - x0 < 1.0 {
            continue;
        }
        let (a, b) = (x0.max(lo), x1.min(hi));
        let radius = 6.0f32.min(height / 2.0).min((x1 - x0) / 2.0);
        if e.empty {
            let blank = c(p.sheet_cell_blank);
            let mut x = a + 0.5;
            while x < b - 0.5 {
                let to = (x + 3.0).min(b - 0.5);
                shape = shape.line([x, top + 0.5], [to, top + 0.5], 1.0, LineCap::Butt, blank).line([x, top + height - 0.5], [to, top + height - 0.5], 1.0, LineCap::Butt, blank);
                x += 6.0;
            }
            if x0 >= lo {
                shape = shape.line([x0 + 0.5, top + 0.5], [x0 + 0.5, top + height - 0.5], 1.0, LineCap::Butt, blank);
            }
            if x1 <= hi {
                shape = shape.line([x1 - 0.5, top + 0.5], [x1 - 0.5, top + height - 0.5], 1.0, LineCap::Butt, blank);
            }
            continue;
        }
        // The tween's violet is translucent over the sheet: laid over it here, so the bar can be drawn in pieces.
        let fill = if e.tween { over(p.sheet_cell_tween, p.sheet_surface) } else { c(p.sheet_cell) };
        shape = bar(shape, a, top, (b - a).max(0.0), height, radius, fill);
        if step >= 10.0 {
            let divider = c(p.sheet_cell_divider);
            for tick in (e.tick + 1).max(ticks.start)..e.end.min(ticks.end + 1) {
                shape = block(shape, (tick as f32 * step).round() - 0.5, top + 4.0, 1.0, height - 8.0, divider);
            }
        }
    }
    // The selected frames on a selected row: one wash and one accent outline around them.
    if let Some((first, last)) = selected {
        let x = first as f32 * step;
        let width = (last - first + 1) as f32 * step;
        let radius = 6.0f32.min(width / 2.0).min(height / 2.0);
        shape = shape.fill_path(&rounded(x + 1.0, top, (width - 2.0).max(2.0), height, radius), c(p.sheet_cell_selected));
        shape = shape.stroke_path(&rounded(x, top - 2.0, width.max(2.0), height + 4.0, 7.0f32.min(width / 2.0)), 2.0, LineCap::Round, c(p.accent_line));
    }
    let under = shape;
    let mut shape = Shape::new();
    // Keys: ink dots at the start of their bar (Camera gold, Scene violet); blank keys and drawings hollow.
    let dot = 2.5f32.max((if size <= 24.0 { 3.5 } else { 4.5f32 }).min(step * 0.34));
    for e in &layer.exposures {
        if e.tick < ticks.start || e.tick > ticks.end {
            continue;
        }
        let cx = (e.tick as f32 + 0.5) * step;
        if e.empty || layer.drawing {
            // A ring 1.5 points wide on a circle of 0.85 dot: the ink disc, then the sheet's disc inside it.
            let ring = dot * 0.85;
            shape = disc(disc(shape, cx, size / 2.0, ring + 0.75, color), cx, size / 2.0, (ring - 0.75).max(0.0), c(p.sheet_surface));
        } else {
            shape = disc(shape, cx, size / 2.0, dot, color);
        }
    }
    // The hovered frame: an outline, so the frame a click lands on is plain.
    if let Some(tick) = hover.filter(|tick| *tick < total && selected.is_none_or(|(first, last)| (*tick as usize) < first || (*tick as usize) > last)) {
        shape = shape.stroke_path(&rounded(tick as f32 * step + 0.75, top - 1.25, step - 1.5, height + 2.5, 6.0f32.min(step / 2.0)), 1.5, LineCap::Round, c(p.sheet_muted));
    }
    if layer.locked {
        shape = block(shape, lo, 0.0, hi - lo, size, with_alpha(c(p.sheet_surface), 0.45));
    }
    (under, shape)
}

/// The cell selected while nothing is chosen (the active layer's, under the playhead): placed at the frame the view
/// was built on, and moved with the playhead by its live offset.
fn cell(at: f64, step: f32, size: f32, follow: &super::Follow, p: &Palette) -> El {
    let (top, height) = cell_box(size);
    let width = step.max(2.0);
    let radius = 6.0f32.min(width / 2.0).min(height / 2.0);
    let ring = 7.0f32.min(width / 2.0);
    el().key("follow-cell").absolute(at as f32 * step, 0.0).size(width, size).live_offset(&follow.offset)
        .child(el().absolute(1.0, top).size((width - 2.0).max(2.0), height).radius(radius).fill(c(p.sheet_cell_selected)))
        // A 2-point ring centred on the outline, as the sheet strokes it: drawn inside a box one point larger.
        .child(el().absolute(-1.0, top - 3.0).size(width + 2.0, height + 6.0).radius(ring + 1.0).border(2.0, c(p.accent_line)))
}

/// The grid past the animation's end: a quieter fill behind a clear end line.
fn backdrop(total: u32, step: f32, ticks: &Range<u32>, height: f32, p: &Palette) -> Shape {
    let end = total as f32 * step;
    let right = (ticks.end + 2) as f32 * step;
    let mut shape = Shape::new();
    if end < right {
        shape = block(shape, end, 0.0, right - end, height, c(p.sheet_hover));
        if total > 0 {
            shape = block(shape, end.round() - 1.0, 0.0, 1.5, height, c(p.sheet_end));
        }
    }
    shape
}

/// The ruler (`_paintRuler`): a shaded column under every number, a tick at each frame's edge, the numbers every 5
/// frames (wider apart zoomed out; lighter past the end), and the line under it.
fn ruler(total: u32, step: f32, ticks: &Range<u32>, height: f32, p: &Palette) -> El {
    let interval = if step < 2.0 { 50 } else if step < 5.0 { 20 } else if step < 9.0 { 10 } else { 5 };
    let first = ticks.start;
    let last = ticks.end;
    let mut shape = backdrop(total, step, ticks, height, p);
    for tick in first..=last {
        if (tick + 1) % interval == 0 {
            shape = block(shape, (tick as f32 * step).round(), 0.0, step.round().max(1.0), height, c(p.sheet_row_alt));
        }
    }
    if step >= 6.0 {
        for tick in first.max(1)..=last {
            shape = block(shape, (tick as f32 * step).round(), height - 5.0, 1.0, 4.0, c(p.sheet_tick));
        }
    }
    let lo = first as f32 * step - 8.0;
    shape = block(shape, lo, height - 1.0, (last + 2) as f32 * step - lo, 1.0, c(p.sheet_line));
    let numbers = (first..=last).filter(|tick| *tick == 0 || (tick + 1) % interval == 0).map(|tick| {
        let x = (tick as f32 + 0.5) * step;
        let weight = if tick < total { 500.0 } else { 400.0 };
        el().absolute(x - 20.0, 0.0).size(40.0, height).center().child(text((tick + 1).to_string()).font(rune::TextStyle::new(11.0, weight).features("'tnum' 1")).color(c(p.sheet_muted)))
    });
    el().absolute(0.0, 0.0).size((last + 2) as f32 * step, height).child(canvas(shape).absolute(0.0, 0.0).size((last + 2) as f32 * step, height)).children(numbers)
}

/// The label of one row: its marker, its name, eye and lock (`_paintLabels`).
fn label(s: &State, layer: &Layer, size: f32, selected: bool, active: bool, p: &Palette) -> El {
    let id = layer.id.clone();
    let system = matches!(layer.kind, RowKind::Camera | RowKind::Scene);
    let track_ink = match layer.kind {
        RowKind::Camera => Some(c(p.sheet_camera_line)),
        RowKind::Scene => Some(c(p.sheet_scene_line)),
        _ => None,
    };
    let fill = match (selected, layer.kind) {
        (true, RowKind::Camera) => c(p.sheet_camera_tint),
        (true, RowKind::Scene) => c(p.sheet_scene_tint),
        (true, _) => c(p.sheet_selected),
        _ => c(p.sheet_surface),
    };
    let ink = if layer.hidden { c(p.text_3) } else if let Some(ink) = track_ink { ink } else if layer.locked { c(p.sheet_muted) } else { c(p.text_1) };
    let weight = if system || active || layer.folder { 600.0 } else { 450.0 };
    let marker = match layer.kind {
        RowKind::Camera => ic("camera", 14.0, track_ink.unwrap_or(ink)),
        RowKind::Scene => ic("scene", 14.0, track_ink.unwrap_or(ink)),
        RowKind::Folder => ic("folder", 14.0, c(p.text_3)),
        RowKind::Layer => {
            let dot = layer.color.map_or(c(p.sheet_layer), |at| crate::ui::rgb(trial_shell::core::timeline::LAYER_COLORS[at].1));
            el().size(14.0, 14.0).center().child(el().size(8.0, 8.0).radius(4.0).fill(dot))
        }
    };
    let renaming = s.timeline_ui.renaming.as_deref() == Some(layer.id.as_str());
    let name: El = if renaming {
        text_input(&s.timeline_ui.rename, BODY)
            .key("layer-rename")
            .single_line()
            .grow(1.0)
            .py(5.0)
            .px(6.0)
            .radius(4.0)
            .border(1.0, c(p.sheet_accent))
            .fill(c(p.sheet_surface))
            .color(c(p.text_1))
            .on_edit(|s: &mut State| &mut s.timeline_ui.rename)
            .on_submit({
                let id = id.clone();
                move |s: &mut State, tx: &mut Tx| {
                    let name = s.timeline_ui.rename.text.clone();
                    s.timeline_ui.renaming = None;
                    if !name.trim().is_empty() {
                        edit(s, Edit::RenameLayer { id: id.clone(), name });
                    } else {
                        edit(s, Edit::Rename(None));
                    }
                    tx.blur();
                }
            })
    } else {
        text(crate::ui::label(s, &layer.name)).font(rune::TextStyle::new(12.0, weight)).color(ink).truncate().grow(1.0)
    };
    let disclosure = layer.folder.then(|| {
        let id = id.clone();
        el().key(format!("fold-{}", layer.id))
            .size(16.0, 24.0)
            .center()
            .on_press(move |s: &mut State| edit(s, Edit::Collapse { id: id.clone() }))
            .child(ic(if layer.collapsed { "chevron-right" } else { "chevron-down" }, 12.0, c(p.text_3)))
    });
    let state_button = |key: String, glyph: &str, on: bool| {
        el().key(key).size(24.0, 24.0).radius(5.0).center().hover(c(p.sheet_hover)).child(ic(glyph, 14.0, if on { c(p.text_1) } else { c(p.text_3) }))
    };
    let eye = (!layer.folder).then(|| {
        let id = id.clone();
        let visible = !layer.hidden;
        state_button(format!("eye-{}", layer.id), if layer.hidden { "eye-off" } else { "eye" }, layer.hidden).on_press(move |s: &mut State| edit(s, Edit::Visible { id: id.clone(), visible: !visible }))
    });
    let lock = (!layer.folder).then(|| {
        let id = id.clone();
        let locked = layer.locked;
        state_button(format!("lock-{}", layer.id), if layer.locked { "lock" } else { "unlock" }, layer.locked).on_press(move |s: &mut State| edit(s, Edit::Locked { id: id.clone(), locked: !locked }))
    });
    let accent = if active {
        let (width, color) = match layer.kind {
            RowKind::Camera => (3.0, c(p.sheet_camera_accent)),
            RowKind::Scene => (3.0, c(p.sheet_scene_accent)),
            _ => (2.0, c(p.sheet_accent)),
        };
        Some(el().absolute(0.0, 0.0).size(width, size).fill(color))
    } else {
        None
    };
    let indent = if layer.depth > 0 { 16.0 } else { 0.0 };
    let folder = layer.folder;
    let press_id = id.clone();
    let menu_id = id.clone();
    let rename_id = id.clone();
    row()
        .key(format!("label-{}", layer.id))
        .size(s.session.core().timeline().model().geometry.label_width as f32, size)
        .pl(8.0 + indent)
        .pr(6.0)
        .gap(2.0)
        .items_center()
        .fill(fill)
        .hover(if selected { fill } else { c(p.sheet_hover) })
        .children(disclosure)
        .child(row().grow(1.0).min_w(0.0).h(size.min(30.0)).px(4.0).gap(8.0).items_center().child(marker).child(name))
        .children(eye)
        .children(lock)
        .children(accent)
        .child(el().absolute(0.0, size - 1.0).w_full().h(1.0).fill(c(p.sheet_lane)))
        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            s.timeline_ui.focused = true;
            match drag.phase {
                DragPhase::Down => {
                    if folder {
                        return;
                    }
                    let mods = tx.mods();
                    s.timeline(CommandId::TimelineSelectLayer, Payload::Layer { id: press_id.clone(), modifiers: Modifiers { extend: mods.shift, toggle: mods.cmd } });
                    s.timeline_ui.gesture = Gesture::Layer { id: press_id.clone(), to: None, moved: false };
                }
                DragPhase::Move => {
                    if folder || matches!(press_id.as_str(), "camera" | "scene") || (drag.dx.abs() + drag.dy.abs()) < 4.0 {
                        return;
                    }
                    let model = s.session.core().timeline().model();
                    let g = &model.geometry;
                    let rows = model.row_count;
                    let own = model.layers.iter().find(|row| row.id == press_id).map(|row| row.index);
                    let y = own.map_or(0.0, |at| g.row_y(at, rows)) + f64::from(drag.y);
                    let to = g.row(y, rows).map(|row| row.max(2));
                    s.timeline_ui.gesture = Gesture::Layer { id: press_id.clone(), to, moved: true };
                }
                DragPhase::Up => {
                    if let Gesture::Layer { id, to: Some(to), moved: true } = std::mem::take(&mut s.timeline_ui.gesture) {
                        edit(s, Edit::Reorder { id, to });
                    }
                    s.timeline_ui.gesture = Gesture::None;
                }
            }
        })
        .on_double_press(move |s: &mut State| {
            if !matches!(rename_id.as_str(), "camera" | "scene") {
                edit(s, Edit::Rename(Some(rename_id.clone())));
            }
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| layer_menu(s, &menu_id, press, tx))
}

/// A layer's menu (`timelineLayerMenuGroups`), or a folder's (`timeline-layer-folders.mjs`).
fn layer_menu(s: &mut State, id: &str, press: rune::PointerPress, tx: &mut Tx) {
    let model = s.session.core().timeline().model();
    let Some(layer) = model.layers.iter().find(|row| row.id == id).cloned() else { return };
    let name = crate::ui::label(s, &layer.name);
    let w = |key: &'static str| words(s, key);
    let menu = if layer.folder {
        PopupMenu::new()
            .item(PopupItem::new("-", name.clone()).enabled(false))
            .item(PopupItem::new("rename", w("layerFolders.rename")))
            .item(PopupItem::new("fold", crate::ui::msg(s, &Msg::new(if layer.collapsed { "layerFolders.expand" } else { "layerFolders.collapse" }).with("name", name.clone()))))
            .separator()
            .item(PopupItem::new("delete", w("common.delete")).danger())
    } else if matches!(layer.kind, RowKind::Camera | RowKind::Scene) {
        PopupMenu::new()
            .item(PopupItem::new("-", name.clone()).enabled(false))
            .submenu(
                w("timelineMenu.visibilityAndLock"),
                PopupMenu::new()
                    .item(PopupItem::new("visible", w(if layer.hidden { "layerTimeline.showLayer" } else { "layerTimeline.hideLayer" })))
                    .item(PopupItem::new("locked", w(if layer.locked { "layerTimeline.unlockLayer" } else { "layerTimeline.lockLayer" }))),
            )
    } else {
        let colors = PopupMenu::new().item(PopupItem::new("color-none", w("layerTimeline.noColor")).checked(layer.color.is_none())).items(
            trial_shell::core::timeline::LAYER_COLORS.iter().enumerate().map(|(at, (color, _))| {
                let key = format!("layerTimeline.color.{color}");
                PopupItem::new(format!("color-{at}"), crate::ui::msg(s, &Msg::owned(key))).checked(layer.color == Some(at))
            }),
        );
        let layers = model.layers.iter().filter(|row| row.kind == RowKind::Layer).count();
        PopupMenu::new()
            .item(PopupItem::new("-", name.clone()).enabled(false))
            .item(PopupItem::new("rename", w("layerTimeline.renameLayer")))
            .submenu(w("layerTimeline.layerColor"), colors)
            .separator()
            .submenu(
                w("timelineMenu.organize"),
                PopupMenu::new().item(PopupItem::new("up", w("layerTimeline.moveLayerUp"))).item(PopupItem::new("down", w("layerTimeline.moveLayerDown"))).item(PopupItem::new("duplicate", w("native.timeline.duplicateLayer"))).separator().item(PopupItem::new("folder", w("layerFolders.newFolder"))),
            )
            .submenu(
                w("timelineMenu.visibilityAndLock"),
                PopupMenu::new()
                    .item(PopupItem::new("visible", w(if layer.hidden { "layerTimeline.showLayer" } else { "layerTimeline.hideLayer" })))
                    .item(PopupItem::new("locked", w(if layer.locked { "layerTimeline.unlockLayer" } else { "layerTimeline.lockLayer" }))),
            )
            .separator()
            .submenu(w("timelineMenu.newLayer"), PopupMenu::new().item(PopupItem::new("new", w("layerTimeline.newLayer"))).item(PopupItem::new("new-drawing", w("layerTimeline.newDrawingLayer"))))
            .separator()
            .item(PopupItem::new("delete", w("layerTimeline.deleteLayer")).danger().enabled(!layer.locked && layers > 1))
    };
    let id = id.to_string();
    tx.open_menu(menu, press, move |s: &mut State, picked, _tx| {
        let Some(picked) = picked else { return };
        let id = id.clone();
        match picked {
            "rename" => edit(s, Edit::Rename(Some(id))),
            "fold" => edit(s, Edit::Collapse { id }),
            "delete" => edit(s, Edit::DeleteLayer { id }),
            "visible" => edit(s, Edit::Visible { id, visible: layer.hidden }),
            "locked" => edit(s, Edit::Locked { id, locked: !layer.locked }),
            "up" => edit(s, Edit::Step { id, by: -1 }),
            "down" => edit(s, Edit::Step { id, by: 1 }),
            "folder" => edit(s, Edit::NewFolder),
            "duplicate" => edit(s, Edit::DuplicateLayer { id }),
            "new" => edit(s, Edit::NewLayer { drawing: false }),
            "new-drawing" => edit(s, Edit::NewLayer { drawing: true }),
            "color-none" => edit(s, Edit::Color { id, color: None }),
            other => {
                if let Some(at) = other.strip_prefix("color-").and_then(|n| n.parse::<usize>().ok()) {
                    edit(s, Edit::Color { id, color: Some(at) });
                }
            }
        }
    });
}

/// A cell's menu (`_menu`): named after the frames it acts on; then the grid's own menu over the ruler and the empty
/// rows.
fn cell_menu(s: &mut State, on_row: bool, press: rune::PointerPress, tx: &mut Tx) {
    let w = |key: &'static str| words(s, key);
    let menu = if on_row {
        let tick = s.session.core().timeline().model().tick.floor().max(0.0) as usize;
        let range = s.session.core().view_state().range().clone();
        let (first, last) = (range.first().unwrap_or(tick), range.last().unwrap_or(tick));
        let heading = if last > first {
            crate::ui::msg(s, &Msg::new("layerTimeline.framesRange").with("first", (first + 1) as f64).with("last", (last + 1) as f64))
        } else {
            crate::ui::msg(s, &Msg::new("filmstrip.card").with("frame", (first + 1) as f64))
        };
        let model = s.session.core().timeline().model();
        let (can_copy, can_paste) = (model.can_copy, model.can_paste);
        PopupMenu::new()
            .item(PopupItem::new("-", heading).enabled(false))
            .item(PopupItem::new("add", w("layerTimeline.addFrame")))
            .item(PopupItem::new("easing", w("layerTimeline.changeEasing")))
            .item(PopupItem::new("extend", w("layerTimeline.extendExposure")))
            .separator()
            .item(PopupItem::new("blank", w("commands.insertBlankKey")))
            .item(PopupItem::new("copied", w("commands.insertCopiedKey")))
            .separator()
            .item(PopupItem::new("copy", w("layerTimeline.copyFrames")).enabled(can_copy))
            .item(PopupItem::new("cut", w("layerTimeline.cutFrames")).enabled(can_copy))
            .item(PopupItem::new("paste", w("layerTimeline.pasteFrames")).enabled(can_paste))
            .separator()
            .item(PopupItem::new("clear", w("layerTimeline.deleteSelectedKeys")).enabled(last > 0))
            .item(PopupItem::new("remove", w("layerTimeline.removeFrames")))
    } else {
        PopupMenu::new()
            .item(PopupItem::new("-", w("layerTimeline.view")).enabled(false))
            .item(PopupItem::new("fit", w("layerTimeline.fitAnimation")))
            .item(PopupItem::new("reveal", w("layerTimeline.revealPlayhead")))
            .separator()
            .item(PopupItem::new("-", w("layerTimeline.layers")).enabled(false))
            .item(PopupItem::new("new", w("layerTimeline.newLayer")))
            .item(PopupItem::new("folder", w("layerFolders.newFolder")))
            .item(PopupItem::new("find", w("timeline.findLayers")))
            .item(PopupItem::new("show-all", w("layerTimeline.showAllLayersOnCanvas")))
            .item(PopupItem::new("unlock-all", w("layerTimeline.unlockAllLayers")))
            .separator()
            .item(PopupItem::new("camera", w("layerTimeline.selectCamera")))
            .item(PopupItem::new("scene", w("layerTimeline.selectScene")))
    };
    let at = [press.x, press.y];
    tx.open_menu(menu, press, move |s: &mut State, picked, _tx| match picked {
        Some("add") => s.run(CommandId::AddFrame),
        Some("easing") => {
            let easing = s.session.core().timeline().model().easing.unwrap_or_default();
            s.timeline_ui.easing = Some(super::popovers::EasingOpen { at, easing, handle: None });
        }
        Some("copy") => edit(s, Edit::Copy),
        Some("cut") => edit(s, Edit::Cut),
        Some("paste") => edit(s, Edit::Paste),
        Some("extend") => s.run(CommandId::ExtendKeyframe),
        Some("blank") => s.run(CommandId::InsertBlankKey),
        Some("copied") => s.run(CommandId::InsertCopiedKey),
        Some("clear") => s.run(CommandId::ClearKeys),
        Some("remove") => s.run(CommandId::RemoveFrames),
        Some("fit") => s.send(Command::Timeline(Event::Fit)),
        Some("reveal") => {
            let tick = s.session.core().timeline().model().tick;
            s.timeline(CommandId::TimelineSeek, Payload::Number(tick));
        }
        Some("new") => edit(s, Edit::NewLayer { drawing: false }),
        Some("folder") => edit(s, Edit::NewFolder),
        Some("find") => {
            s.timeline_ui.searching = true;
            s.timeline_ui.search.focused = true;
        }
        Some("show-all") => edit(s, Edit::ShowAllLayers),
        Some("unlock-all") => edit(s, Edit::UnlockAllLayers),
        Some(id @ ("camera" | "scene")) => s.timeline(CommandId::TimelineSelectLayer, Payload::Layer { id: id.to_string(), modifiers: Modifiers::default() }),
        _ => {}
    });
}

/// The layer list's header: Layers (Find layers' field takes its place), New layer and its menu, Filter, Find.
fn label_head(s: &State, width: f32, height: f32, p: &Palette) -> El {
    let head_button = |key: &str, glyph: &str, on: bool| {
        el().key(key)
            .size(24.0, 24.0)
            .radius(6.0)
            .center()
            .fill(if on { c(p.accent_soft) } else { Color::TRANSPARENT })
            .hover(c(p.surface_hover))
            .child(ic(glyph, 14.0, if on { c(p.accent_text_strong) } else { c(p.sheet_muted) }))
    };
    let title: El = if s.timeline_ui.searching {
        row()
            .key("layer-search")
            .grow(1.0)
            .min_w(0.0)
            .h(26.0)
            .px(4.0)
            .gap(6.0)
            .items_center()
            .radius(5.0)
            .border(1.0, if s.timeline_ui.search.focused { c(p.sheet_accent) } else { Color::TRANSPARENT })
            .child(ic("search", 13.0, c(p.sheet_muted)))
            .child(
                text_input(&s.timeline_ui.search, BODY)
                    .key("layer-search-field")
                    .single_line()
                    .grow(1.0)
                    .placeholder(words(s, "timeline.findLayers"), c(p.text_placeholder))
                    .color(c(p.sheet_ink))
                    .on_edit(|s: &mut State| &mut s.timeline_ui.search)
                    .on_submit(|_s: &mut State, tx: &mut Tx| tx.blur()),
            )
            .child(el().key("layer-search-clear").size(20.0, 20.0).radius(5.0).center().hover(c(p.surface_hover)).on_press(|s: &mut State| {
                s.timeline_ui.search = TextEdit::new("");
                s.timeline_ui.searching = false;
                edit(s, Edit::Filter(String::new()));
            }).child(ic("close", 12.0, c(p.sheet_muted))))
    } else {
        text(words(s, "timeline.layers")).font(rune::TextStyle::new(11.0, 600.0)).color(c(p.text_3)).grow(1.0)
    };
    let filtering = !s.session.core().timeline().model().filter.is_empty();
    row()
        .key("layers-head")
        .absolute(0.0, 0.0)
        .size(width, height)
        .pl(14.0)
        .pr(4.0)
        .gap(4.0)
        .items_center()
        .fill(c(p.sheet_surface))
        .child(title)
        .child(
            row()
                .items_center()
                .child(head_button("layer-add", "plus", false).on_press(|s: &mut State| edit(s, Edit::NewLayer { drawing: false })))
                .child(
                    el().key("layer-add-more").size(16.0, 24.0).radius(6.0).center().hover(c(p.surface_hover)).child(ic("chevron-down", 12.0, c(p.sheet_muted))).on_press_tx(|s: &mut State, tx: &mut Tx| {
                        let menu = PopupMenu::new()
                            .item(PopupItem::new("layer", words(s, "timeline.newLayer")))
                            .item(PopupItem::new("drawing", words(s, "timeline.newDrawingLayer")))
                            .separator()
                            .item(PopupItem::new("folder", words(s, "layerFolders.newFolder")));
                        tx.open_menu(menu, "layer-add-more", |s: &mut State, picked, _tx| match picked {
                            Some("layer") => edit(s, Edit::NewLayer { drawing: false }),
                            Some("drawing") => edit(s, Edit::NewLayer { drawing: true }),
                            Some("folder") => edit(s, Edit::NewFolder),
                            _ => {}
                        });
                    }),
                ),
        )
        .children((!s.timeline_ui.searching).then(|| {
            head_button("layer-filter", "filter", filtering).ml(4.0).on_press(|s: &mut State| {
                s.timeline_ui.searching = true;
                s.timeline_ui.search.focused = true;
            })
        }))
        .children((!s.timeline_ui.searching).then(|| {
            head_button("layer-find", "search", false).on_press(|s: &mut State| {
                s.timeline_ui.searching = true;
                s.timeline_ui.search.focused = true;
            })
        }))
}

/// The selected layers and frames as the sheet shows them: with nothing chosen yet, the active layer's cell under the
/// playhead, as today's sheet starts (`layer-timeline.mjs`: `selectedLayers = [activeLayerId]`, `start = end = tick`);
/// the core's frame commands fall back the same way.
fn chosen(model: &trial_shell::core::timeline::Model) -> (Vec<String>, Option<(usize, usize)>) {
    let layers = if model.selected_layers.is_empty() && !model.active_layer.is_empty() { vec![model.active_layer.clone()] } else { model.selected_layers.to_vec() };
    let tick = model.tick.floor().max(0.0) as usize;
    let span = match &model.selected {
        Selection::Empty => Some((tick, tick)),
        chosen => chosen.first().zip(chosen.last()),
    };
    (layers, span)
}

/// The cell under a point of the grid (points from the sheet's top-left), as the core's geometry says.
fn cell_at(s: &State, x: f64, y: f64) -> Option<(usize, u32)> {
    let model = s.session.core().timeline().model();
    let g = &model.geometry;
    Some((g.row(y, model.row_count)?, g.tick(x)?))
}

pub fn body(s: &State, body: El, size: [f32; 2], p: &Palette) -> El {
    let model = s.session.core().timeline().model();
    let g = &model.geometry;
    let [w, full] = size;
    // The sound under the rows takes its share of the sheet (the core's geometry was told the rows' height).
    let lane_h = super::audio::height(model, full);
    let h = (full - lane_h).max(0.0);
    let names = g.label_width as f32;
    let ruler_h = g.ruler_height as f32;
    let step = g.tick_width as f32;
    let (sx, sy) = (g.scroll_x as f32, g.scroll_y as f32);
    let rows = model.row_count;
    let pinned = g.pinned(rows);
    let pinned_h = if pinned { (rows.min(2) * 24) as f32 } else { 0.0 };
    let ticks = g.ticks();
    let ticks = ticks.start..ticks.end.max(ticks.start);
    let grid_w = (w - names).max(0.0);
    let total = model.total;
    let (selected_layers, span) = chosen(model);
    let hover = s.timeline_ui.hover;
    let moving = if let Gesture::Move { by, .. } = s.timeline_ui.gesture { Some(by) } else { None };
    let resizing = if let Gesture::Resize { frames, .. } = &s.timeline_ui.gesture { Some(*frames) } else { None };
    // The hand is on the playhead, a range of cells, keys, a layer, a scrollbar or the zoom.
    let hand = matches!(s.timeline_ui.gesture, Gesture::Scrub | Gesture::Select | Gesture::Move { .. } | Gesture::Layer { .. } | Gesture::Bar { .. } | Gesture::Zoom | Gesture::Resize { .. } | Gesture::Clip { .. });
    let active = model.active_layer.clone();
    // The playhead, and the cell selected while nothing is chosen, are placed at this frame and follow it live.
    super::placed(s, 0.0);
    let empty = matches!(model.selected, Selection::Empty);
    let frame = model.tick.floor().max(0.0);

    let lane_el = |layer: &Layer, y: f32| {
        let size = g.row_size(layer.index) as f32;
        let chosen_row = selected_layers.iter().any(|id| *id == layer.id);
        // The cell under the playhead is drawn by `cell`, so a lane does not change as the playhead moves.
        let selected = if empty { None } else { chosen_row.then_some(span).flatten() };
        let hover_tick = hover.filter(|(row, _)| *row == layer.index).map(|(_, tick)| tick).filter(|tick| !(empty && chosen_row && f64::from(*tick) == frame));
        let key = LaneKey { version: layer.version, ticks: (ticks.start, ticks.end), step: step.to_bits(), size: size as u32, selected, hover: hover_tick, moving: None, total };
        let width = (ticks.end + 2) as f32 * step;
        let drawn = std::cell::OnceCell::new();
        let shapes = || drawn.get_or_init(|| lane(layer, size, step, ticks.clone(), selected, hover_tick, total, p)).clone();
        let under = memo(format!("lane-{}", layer.id), &key, || canvas(shapes().0).absolute(0.0, 0.0).size(width, size));
        let over = memo(format!("lane-ink-{}", layer.id), &key, || canvas(shapes().1).absolute(0.0, 0.0).size(width, size));
        let cell = (empty && chosen_row && !layer.folder).then(|| cell(frame, step, size, &s.timeline_ui.follow, p));
        // A row without the live cell is drawn from a raster of itself while it does not change (`dock::group`).
        let row = el().key(format!("lane-at-{}", layer.id)).absolute(0.0, y).size(width, size);
        match cell {
            Some(cell) => row.child(under).child(cell).child(over),
            None => row.cache().child(under).child(over),
        }
    };
    let label_el = |layer: &Layer, y: f32| {
        let size = g.row_size(layer.index) as f32;
        let selected = selected_layers.iter().any(|id| *id == layer.id);
        let is_active = layer.id == active;
        let renaming = s.timeline_ui.renaming.as_deref() == Some(layer.id.as_str());
        let dragging = matches!(&s.timeline_ui.gesture, Gesture::Layer { id, moved: true, .. } if *id == layer.id);
        let version = (layer.version, selected, is_active, renaming, layer.collapsed, size as u32, names as u32, dragging);
        let built = if renaming { label(s, layer, size, selected, is_active, p) } else { memo(format!("label-{}", layer.id), version, || label(s, layer, size, selected, is_active, p)) };
        el().key(format!("label-at-{}", layer.id)).absolute(0.0, y).size(names, size).opacity(if dragging { 0.6 } else { 1.0 }).child(built)
    };

    // The rows that scroll, and the pinned Camera and Scene over them: each set in a clip, moved by the scroll.
    let scrolling: Vec<&Layer> = model.layers.iter().filter(|layer| !(pinned && layer.index < 2)).collect();
    let fixed: Vec<&Layer> = model.layers.iter().filter(|layer| pinned && layer.index < 2).collect();
    let top = ruler_h + pinned_h;
    let body_h = (h - top).max(0.0);
    let lanes = el()
        .key("lanes")
        .absolute(names, top)
        .size(grid_w, body_h)
        .clip_rounded(0.0)
        .child(
            held(el().key("lanes-scroll"), hand)
                .absolute(-sx, -sy - pinned_h)
                .size((ticks.end + 2) as f32 * step, (body_h + sy + pinned_h).max(0.0))
                .child(canvas(backdrop(total, step, &ticks, body_h + sy + pinned_h + 32.0, p)).absolute(0.0, 0.0).size((ticks.end + 2) as f32 * step, body_h + sy + pinned_h + 32.0))
                .children(scrolling.iter().map(|layer| lane_el(layer, g.row_top(layer.index) as f32))),
        );
    let labels = el()
        .key("labels")
        .cache()
        .absolute(0.0, top)
        .size(names, body_h)
        .clip_rounded(0.0)
        .fill(c(p.sheet_surface))
        .child(held(el().key("labels-scroll").absolute(0.0, -sy - pinned_h).size(names, (body_h + sy + pinned_h).max(0.0)).children(scrolling.iter().map(|layer| label_el(layer, g.row_top(layer.index) as f32))), hand));
    let mut sheet = body.fill(c(p.sheet_surface)).child(lanes).child(labels);
    if !fixed.is_empty() {
        sheet = sheet
            .child(
                el().key("pinned-lanes")
                    .absolute(names, ruler_h)
                    .size(grid_w, pinned_h)
                    .clip_rounded(0.0)
                    .fill(c(p.sheet_surface))
                    .child(
                        held(el().absolute(-sx, 0.0), hand)
                            .size((ticks.end + 2) as f32 * step, pinned_h)
                            .child(canvas(backdrop(total, step, &ticks, pinned_h, p)).absolute(0.0, 0.0).size((ticks.end + 2) as f32 * step, pinned_h))
                            .children(fixed.iter().map(|layer| lane_el(layer, g.row_top(layer.index) as f32))),
                    ),
            )
            .child(el().key("pinned-labels").absolute(0.0, ruler_h).size(names, pinned_h).children(fixed.iter().map(|layer| label_el(layer, g.row_top(layer.index) as f32))));
        if sy > 0.0 {
            sheet = sheet.child(el().absolute(0.0, top - 1.0).size(w, 1.0).fill(c(p.sheet_line)));
        }
    }
    if model.layers.iter().all(|layer| layer.index < 2) && !model.filter.is_empty() {
        sheet = sheet.child(el().absolute(12.0, top + 28.0).w(names - 24.0).child(text(words(s, "layerTimeline.noMatchingLayers")).font(SMALL).color(c(p.sheet_muted))));
    }

    // While keys are dragged: their outline where they will land, on each selected row.
    if let (Some(by), Some((first, last))) = (moving, span) {
        for layer in model.layers.iter().filter(|layer| selected_layers.iter().any(|id| *id == layer.id)) {
            let size = g.row_size(layer.index) as f32;
            let y = g.row_y(layer.index, rows) as f32;
            let x = names + (first as i64 + by) as f32 * step - sx;
            let width = (last - first + 1) as f32 * step;
            if y >= ruler_h && x + width > names {
                sheet = sheet.child(el().absolute(x + 1.5, y + 3.0).size((width - 3.0).max(2.0), size - 6.0).radius(6.0).border(1.5, c(p.accent_line)).border_dash(4.0, 3.0).instant_changes());
            }
        }
    }
    // A layer being moved: a line where it will land.
    if let Gesture::Layer { to: Some(to), moved: true, .. } = &s.timeline_ui.gesture {
        let y = g.row_y(*to, rows) as f32;
        sheet = sheet.child(el().absolute(4.0, y - 1.0).size(names - 8.0, 2.0).radius(1.0).fill(c(p.accent)).instant_changes());
    }

    // The ruler, the playback range and the onion markers over it, and the head of the layer list.
    let ruler_key = (ticks.start, ticks.end, step.to_bits(), total, ruler_h as u32);
    let ruler_el = memo("ruler-numbers", ruler_key, || ruler(total, step, &ticks, ruler_h, p));
    let mut ruler_box = el().key("ruler").cache().absolute(names, 0.0).size(grid_w, ruler_h).clip_rounded(0.0).fill(c(p.sheet_surface)).child(held(el().absolute(-sx, 0.0), hand).child(ruler_el));
    if let Some((first, end)) = model.transport.range {
        let x0 = first as f32 * step - sx;
        let x1 = end as f32 * step - sx;
        ruler_box = ruler_box
            .child(el().absolute(x0, ruler_h - 6.0).size((x1 - x0).max(1.0), 6.0).radius(3.0).fill(with_alpha(c(p.accent), 0.26)))
            .child(range_handle(x0 - 7.0, ruler_h, true, p))
            .child(range_handle(x1 - 7.0, ruler_h, false, p));
    }
    let tick = model.tick.floor().max(0.0);
    // The onion range, beside the ruler rather than in it: it moves with the playhead by the live offset (`Follow`), and
    // a live value inside the ruler would keep its raster from being reused. Its place is there with onion skins off
    // too (empty): a child that comes and goes would shift the unkeyed lines after it, and Rune would spring one line's
    // box into the other's.
    let mut onion = el().key("onion-range").absolute(names, 0.0).size(grid_w, ruler_h).clip_rounded(0.0);
    if model.onion.on {
        let play = (tick as f32 + 0.5) * step - sx;
        let before = (tick as f32 - model.onion.before as f32 + 0.5).max(0.5) * step - sx;
        let after = (tick as f32 + model.onion.after as f32 + 0.5) * step - sx;
        let ink_before = crate::ui::rgb([0xe8, 0x5d, 0x75]);
        let ink_after = crate::ui::rgb([0x3d, 0xb8, 0x7a]);
        let mut range = el().absolute(0.0, 0.0).size(grid_w, ruler_h).live_offset(&s.timeline_ui.follow.offset);
        if model.onion.before > 0 {
            range = range
                .child(el().absolute(before, ruler_h - 6.0).size((play - before).max(0.0), 6.0).fill(with_alpha(ink_before, 0.26)))
                .child(el().absolute(before - 8.0, 5.0).size(6.0, ruler_h - 6.0).border_sides([2.5, 0.0, 2.5, 2.5], ink_before).radius(2.0));
        }
        if model.onion.after > 0 {
            range = range
                .child(el().absolute(play, ruler_h - 6.0).size((after - play).max(0.0), 6.0).fill(with_alpha(ink_after, 0.26)))
                .child(el().absolute(after + 2.0, 5.0).size(6.0, ruler_h - 6.0).border_sides([2.5, 2.5, 2.5, 0.0], ink_after).radius(2.0));
        }
        onion = onion.child(held(range, hand));
    }
    sheet = sheet
        .child(held(ruler_box, matches!(s.timeline_ui.gesture, Gesture::Range { .. })))
        .child(onion)
        .child(label_head(s, names, ruler_h, p))
        .child(el().absolute(0.0, ruler_h - 1.0).size(names, 1.0).fill(c(p.sheet_line)))
        .child(el().absolute(names - 1.0, 0.0).size(1.0, h).fill(c(p.sheet_line)));

    // The pointer over the grid: scrub on the ruler; select, extend, drag the selected keys, or open a menu in the rows.
    let grid = el()
        .key("grid-input")
        .absolute(names, 0.0)
        .size(grid_w, h)
        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| grid_drag(s, drag, tx, names))
        .on_pointer_move_local(move |s: &mut State, at: PointerEvent, tx: &mut Tx| {
            let cell = if f64::from(at.y) >= s.session.core().timeline().model().geometry.ruler_height { cell_at(s, f64::from(names + at.x), f64::from(at.y)) } else { None };
            if cell == s.timeline_ui.hover {
                tx.live_only();
            } else {
                s.timeline_ui.hover = cell;
            }
        })
        .on_hover_change(|s: &mut State, inside: bool, _tx: &mut Tx| {
            s.timeline_ui.focused = inside || s.timeline_ui.focused;
            if !inside {
                s.timeline_ui.hover = None;
            }
        })
        .on_secondary_press_local(move |s: &mut State, at: PointerEvent, tx: &mut Tx| {
            let point = [f64::from(names + at.x), f64::from(at.y)];
            let cell = cell_at(s, point[0], point[1]);
            let on_row = cell.is_some_and(|(row, _)| s.session.core().timeline().model().layers.iter().any(|layer| layer.index == row && !layer.folder));
            if on_row {
                let (row, tick) = cell.unwrap_or_default();
                let model = s.session.core().timeline().model();
                let (layers, span) = chosen(model);
                let inside = model.layers.iter().find(|layer| layer.index == row).is_some_and(|layer| layers.contains(&layer.id)) && span.is_some_and(|(first, last)| (first..=last).contains(&(tick as usize)));
                if !inside {
                    s.timeline(CommandId::TimelineSelectCell, Payload::Cell { point, modifiers: Modifiers::default() });
                }
            }
            cell_menu(s, on_row, at.window(), tx);
        })
        .on_wheel(move |s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
            let geometry = &s.session.core().timeline().model().geometry;
            if wheel.mods.cmd || wheel.mods.ctrl {
                // A mouse notch is about 16 % (`wheelZoom`); the frame under the pointer stays where it is.
                let factor = (-(f64::from(wheel.dy)).clamp(-240.0, 240.0) * -0.0015 * 1.0).exp();
                let zoom = geometry.tick_width * factor.max(0.0);
                s.send(Command::Timeline(Event::Zoom { tick_width: zoom, anchor: Some(f64::from(wheel.x)) }));
                return true;
            }
            let sideways = wheel.mods.shift || wheel.dx.abs() > wheel.dy.abs();
            let (dx, dy) = if sideways { (f64::from(if wheel.dx != 0.0 { wheel.dx } else { wheel.dy }), 0.0) } else { (0.0, f64::from(wheel.dy)) };
            let (x, y) = (geometry.scroll_x - dx, geometry.scroll_y - dy);
            s.send(Command::Timeline(Event::Scroll { x, y }));
            true
        });
    sheet = sheet.child(grid);

    // The chosen exposure's end: a grip on its row while the pointer is on that row (or dragging it), which drags the
    // pose longer or shorter (today's edge drag).
    if let Some(grip) = &model.grip
        && let Some(layer) = model.layers.iter().find(|layer| layer.id == grip.layer)
        && (hover.is_some_and(|(row, _)| row == layer.index) || resizing.is_some())
    {
        let size = g.row_size(layer.index) as f32;
        let y = g.row_y(layer.index, rows) as f32;
        let end = grip.tick + resizing.unwrap_or(grip.end - grip.tick);
        let x = names + end as f32 * step - sx;
        if x > names - 4.0 && x < w + 4.0 && y >= ruler_h {
            let (id, tick, frames) = (grip.layer.clone(), grip.tick, grip.end - grip.tick);
            let row_index = layer.index;
            sheet = sheet.child(
                el().key("exposure-grip").absolute(x - 6.0, y).size(12.0, size).instant_changes()
                    .child(el().absolute(4.5, size / 2.0 - 7.0).size(3.0, 14.0).radius(1.5).fill(c(p.accent_line)))
                    .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
                        if inside {
                            s.timeline_ui.hover = Some((row_index, end.saturating_sub(1)));
                        }
                    })
                    .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                        s.timeline_ui.focused = true;
                        let step = s.session.core().timeline().model().geometry.tick_width;
                        let next = (i64::from(frames) + (f64::from(drag.dx) / step).round() as i64).clamp(1, 65535) as u32;
                        match drag.phase {
                            DragPhase::Down | DragPhase::Move => s.timeline_ui.gesture = Gesture::Resize { id: id.clone(), tick, frames: next },
                            DragPhase::Up => {
                                s.timeline_ui.gesture = Gesture::None;
                                if next != frames {
                                    edit(s, Edit::Resize { id: id.clone(), tick, frames: next });
                                }
                            }
                        }
                    }),
            );
        }
    }

    // The playhead: a 1.5 pt line under the keys and a tab in the ruler. Red while Auto key keys every edit.
    let x = names + (tick as f32 + 0.5) * step - sx;
    if x >= names - 1.0 && x <= w {
        let (line, tab) = if model.auto_key { (c(p.danger_dot), c(p.danger_dot)) } else { (c(p.sheet_playhead), c(p.sheet_playhead_tab)) };
        let number = (tick as i64 + 1).to_string();
        let tab_w = (number.len() as f32 * 7.0 + 8.0).max(30.0);
        sheet = sheet
            // Placed at this frame; the live offset moves it with the playhead on every frame of playback and scrubbing.
            .child(held(el().key("playhead-line").absolute(x - 0.75, (ruler_h - 20.0) / 2.0 + 10.0).size(1.5, (h - ruler_h / 2.0).max(0.0)).fill(line).live_offset(&s.timeline_ui.follow.offset), hand))
            .child(
                held(el().key("playhead-tab")
                    .absolute(x - tab_w / 2.0, (ruler_h - 20.0) / 2.0)
                    .size(tab_w, 20.0)
                    .radius(6.0)
                    .center()
                    .fill(tab)
                    .border(2.0, c(p.sheet_surface))
                    .live_offset(&s.timeline_ui.follow.offset)
                    .child(text(number).live_text(&s.timeline_ui.follow.number).font(rune::TextStyle::new(11.0, 600.0).features("'tnum' 1")).color(c(p.sheet_playhead_ink))), hand),
            );
    }
    // The timing of keys being dragged, beside the playhead's tab ("12 → 14").
    if let (Some(by), Some((first, _))) = (moving, span) {
        if by != 0 {
            let words = format!("{} \u{2192} {}", first + 1, first as i64 + by + 1);
            sheet = sheet.child(el().absolute((x + 19.0).min(w - 80.0), (ruler_h - 20.0) / 2.0).h(20.0).px(6.0).radius(6.0).center().fill(c(p.accent_soft)).child(text(words).font(LABEL).color(c(p.accent_text))));
        }
    }

    // The scrollbars: a 14 pt target with a slim, quiet thumb.
    let content_w = (total + 60) as f32 * step;
    if content_w > grid_w && grid_w > 0.0 {
        let track = grid_w - BAR;
        let thumb = (track * grid_w / content_w).max(32.0).min(track);
        let at = (sx / (content_w - grid_w).max(1.0)) * (track - thumb);
        let dragging = matches!(s.timeline_ui.gesture, Gesture::Bar { vertical: false, .. });
        sheet = sheet.child(
            el().key("hbar")
                .absolute(names, h - BAR)
                .size(track, BAR)
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| scrollbar(s, drag, false, at, thumb, track, content_w - grid_w))
                .child(el().absolute(at + 4.0, 4.0).size((thumb - 8.0).max(8.0), 6.0).radius(3.0).fill(if dragging { c(p.scrollbar_thumb_hover) } else { c(p.scrollbar_thumb) }).hover(c(p.scrollbar_thumb_hover)).instant_changes()),
        );
    }
    let content_h = g.row_top(rows) as f32 - pinned_h;
    let view_h = h - top;
    if content_h > view_h && view_h > 0.0 {
        let track = view_h - BAR;
        let thumb = (track * view_h / content_h).max(32.0).min(track);
        let at = (sy / (content_h - view_h).max(1.0)) * (track - thumb);
        let dragging = matches!(s.timeline_ui.gesture, Gesture::Bar { vertical: true, .. });
        sheet = sheet.child(
            el().key("vbar")
                .absolute(w - BAR, top)
                .size(BAR, track)
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| scrollbar(s, drag, true, at, thumb, track, content_h - view_h))
                .child(el().absolute(4.0, at + 4.0).size(6.0, (thumb - 8.0).max(8.0)).radius(3.0).fill(if dragging { c(p.scrollbar_thumb_hover) } else { c(p.scrollbar_thumb) }).hover(c(p.scrollbar_thumb_hover)).instant_changes()),
        );
    }
    // The sound under the rows, and the playhead through it.
    if lane_h > 0.0 {
        sheet = sheet.child(super::audio::view(s, names, w, h, lane_h, p));
        let x = names + (tick as f32 + 0.5) * step - sx;
        let bar = super::audio::toolbar_height();
        if x >= names && x <= w && lane_h > bar && !model.audio.tracks.is_empty() {
            let line = if model.auto_key { c(p.danger_dot) } else { c(p.sheet_playhead) };
            // Placed at this frame and moved with the playhead by its live offset, as the sheet's line is.
            sheet = sheet.child(held(el().key("playhead-audio").absolute(x - 0.75, h + bar).size(1.5, lane_h - bar).fill(line).live_offset(&s.timeline_ui.follow.offset), hand));
        }
    }
    sheet.on_wheel(|s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
        // Over the layer names the wheel scrolls the rows, as it does over the grid.
        let geometry = &s.session.core().timeline().model().geometry;
        let (x, y) = (geometry.scroll_x, geometry.scroll_y - f64::from(wheel.dy));
        s.send(Command::Timeline(Event::Scroll { x, y }));
        true
    })
}

fn range_handle(x: f32, height: f32, first: bool, p: &Palette) -> El {
    el().key(if first { "range-first" } else { "range-last" })
        .absolute(x, 0.0)
        .size(14.0, height)
        .radius(4.0)
        .hover(with_alpha(c(p.accent), 0.14))
        .child(el().absolute(4.0, 5.0).size(6.0, height - 6.0).radius(2.0).border(2.5, c(p.accent)))
        .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let model = s.session.core().timeline().model();
            let Some((start, end)) = model.transport.range else { return };
            let g = &model.geometry;
            let x = g.label_width + f64::from(x + 7.0 + drag.dx) - 0.0;
            let tick = g.tick(x).unwrap_or(0);
            // The range is 1-based and inclusive in the command, half-open in the model.
            let (from, to) = if first { (f64::from(tick.min(end.saturating_sub(1))) + 1.0, f64::from(end)) } else { (f64::from(start) + 1.0, f64::from(tick.max(start + 1))) };
            s.timeline_ui.gesture = if drag.phase == DragPhase::Up { Gesture::None } else { Gesture::Range { first } };
            s.timeline(CommandId::TimelinePlaybackRange, Payload::Range { first: from, last: to });
        })
}

fn scrollbar(s: &mut State, drag: &mut Drag, vertical: bool, at: f32, thumb: f32, track: f32, room: f32) {
    let (along, travel) = if vertical { (drag.y, drag.dy) } else { (drag.x, drag.dx) };
    if drag.phase == DragPhase::Down {
        // A press on the track away from the thumb brings the thumb's middle there.
        let grab = if along >= at && along <= at + thumb { along - at } else { thumb / 2.0 };
        drag.data = grab;
        s.timeline_ui.gesture = Gesture::Bar { vertical, grab };
    }
    let start = if vertical { drag.start_y } else { drag.start_x };
    let thumb_at = (start + travel - drag.data).clamp(0.0, (track - thumb).max(0.0));
    let offset = f64::from(thumb_at / (track - thumb).max(1.0) * room);
    let geometry = &s.session.core().timeline().model().geometry;
    let (x, y) = if vertical { (geometry.scroll_x, offset) } else { (offset, geometry.scroll_y) };
    s.send(Command::Timeline(Event::Scroll { x, y }));
    if drag.phase == DragPhase::Up {
        s.timeline_ui.gesture = Gesture::None;
    }
}

/// A press in the grid (`_pointerDown`): the ruler scrubs; inside the selection on a selected row the keys move;
/// elsewhere the cell is selected (Shift extends, Ctrl toggles the row) and a drag grows the range.
fn grid_drag(s: &mut State, drag: &mut Drag, tx: &mut Tx, names: f32) {
    s.timeline_ui.focused = true;
    let model = s.session.core().timeline().model();
    let g = &model.geometry;
    let point = [f64::from(names + drag.x), f64::from(drag.y)];
    let start = [f64::from(names + drag.start_x), f64::from(drag.start_y)];
    match drag.phase {
        DragPhase::Down => {
            if start[1] < g.ruler_height {
                s.timeline_ui.gesture = Gesture::Scrub;
                s.timeline(CommandId::TimelineScrub, Payload::Scrub { phase: Phase::Begin, x: start[0] });
                return;
            }
            let mods = tx.mods();
            let cell = cell_at(s, start[0], start[1]);
            let inside = cell.is_some_and(|(row, tick)| {
                let (layers, span) = chosen(model);
                model.layers.iter().find(|layer| layer.index == row).is_some_and(|layer| layers.contains(&layer.id) && !layer.locked) && span.is_some_and(|(first, last)| (first..=last).contains(&(tick as usize)))
            });
            if inside && !mods.shift && !mods.cmd {
                s.timeline_ui.gesture = Gesture::Move { by: 0, copy: mods.alt, scroll: g.scroll_x };
                return;
            }
            s.timeline_ui.gesture = Gesture::Select;
            s.timeline(CommandId::TimelineSelectCell, Payload::Cell { point: start, modifiers: Modifiers { extend: mods.shift, toggle: mods.cmd } });
        }
        DragPhase::Move => match s.timeline_ui.gesture.clone() {
            Gesture::Scrub => {
                s.timeline(CommandId::TimelineScrub, Payload::Scrub { phase: Phase::Move, x: point[0] });
                // The playhead, its number and the time follow live; the view runs only when something else changed
                // (the sheet scrolled along, the playhead left the frames in view).
                super::follow(s);
                if !s.changed() {
                    tx.live_only();
                }
            }
            Gesture::Select => {
                // The range follows the pointer along the row the press began on; at the sheet's edge the sheet scrolls.
                let y = start[1];
                let now = s.session.now();
                s.send(Command::Timeline(Event::EdgeDrag { point: Some([point[0], y]), origin: start[0], extend: true, now }));
                let model = s.session.core().timeline().model();
                let g = &model.geometry;
                if let Some(tick) = g.tick(point[0]) {
                    let x = g.label_width + (f64::from(tick) + 0.5) * g.tick_width - g.scroll_x;
                    let current = model.selected.last();
                    if current != Some(tick as usize) || model.selected.first() == model.selected.last() {
                        s.timeline(CommandId::TimelineSelectCell, Payload::Cell { point: [x, y], modifiers: Modifiers { extend: true, toggle: false } });
                    }
                }
            }
            Gesture::Move { copy, scroll, .. } => {
                // The keys follow the pointer, and the sheet's scroll at its edges.
                let by = ((f64::from(drag.dx) + g.scroll_x - scroll) / g.tick_width).round() as i64;
                let first = chosen(model).1.map_or(0, |(first, _)| first) as i64;
                s.timeline_ui.gesture = Gesture::Move { by: by.max(-first), copy, scroll };
                let now = s.session.now();
                s.send(Command::Timeline(Event::EdgeDrag { point: Some(point), origin: start[0], extend: false, now }));
            }
            _ => {}
        },
        DragPhase::Up => match std::mem::take(&mut s.timeline_ui.gesture) {
            Gesture::Scrub => s.timeline(CommandId::TimelineScrub, Payload::Scrub { phase: Phase::End, x: point[0] }),
            Gesture::Select => {
                let now = s.session.now();
                s.send(Command::Timeline(Event::EdgeDrag { point: None, origin: 0.0, extend: true, now }));
            }
            Gesture::Move { copy, scroll, .. } => {
                let now = s.session.now();
                s.send(Command::Timeline(Event::EdgeDrag { point: None, origin: 0.0, extend: false, now }));
                let model = s.session.core().timeline().model();
                let g = &model.geometry;
                let first = chosen(model).1.map_or(0, |(first, _)| first) as i64;
                let by = (((f64::from(drag.dx) + g.scroll_x - scroll) / g.tick_width).round() as i64).max(-first);
                if by != 0 {
                    edit(s, Edit::MoveKeys { by, copy });
                } else if drag.dx.abs() + drag.dy.abs() < 4.0 {
                    // A click inside the selection selects that one cell.
                    s.timeline(CommandId::TimelineSelectCell, Payload::Cell { point: start, modifiers: Modifiers::default() });
                }
            }
            _ => {}
        },
    }
}

/// While the hand drags something of the sheet (the playhead, a range, keys, a layer, a scrollbar, the zoom), what it
/// drags follows the pointer on the frame of the input; everything else keeps Rune's short springs.
fn held(element: El, dragging: bool) -> El {
    if dragging { element.instant_changes() } else { element }
}
