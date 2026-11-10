//! The Build workspace: the Structure panel, Build's tool rail and its quick actions, the stage header's Build cluster
//! (the tool's hint, the chain and polygon drafts, Edit joints' drag mode, the view aids), the construction surface
//! with its dots, the construction preview over the picture, and the exit question.
//!
//! Everything here is the core's `builder` model drawn as it is; every press is a `Command::Build` event or a registry
//! command. What the person steers (the stage, a row being dragged) has no motion of its own.

use crate::State;
use crate::ui::{BODY, LABEL, SMALL, TITLE, c, ic, label, msg};
use rune::{Color, Drag, El, GrowthSpec, Key, KeyEvent, LineCap, Phase, Shape, TextEdit, Tx, canvas, col, el, row, text, text_input};
use trial_shell::core::builder::{Aid, Event, Exit, Mode, Model, RigMode, Tool, Zone};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::look::Palette;

/// A Structure row's height (`ROW_HEIGHT`).
const ROW: f32 = 30.0;
/// The construction dots' pitch, in points.
const PITCH: f32 = 20.0;

/// What Build's views keep for themselves: the name being typed, a row being dragged, the model version last drawn.
#[derive(Default)]
pub struct Local {
    pub name: Option<TextEdit>,
    /// A row being dragged: its position in the tree, and where it would land.
    pub dragging: Option<(usize, Option<(usize, Zone)>)>,
    seen: u64,
}

fn model(s: &State) -> std::sync::Arc<Model> {
    s.session.core().builder().model().clone()
}

pub fn active(s: &State) -> bool {
    s.session.core().builder().active()
}

fn send(s: &mut State, event: Event) {
    s.send(Command::Build(event));
}

/// This part's turn in the frame loop: the view runs again when the builder's model changed.
pub fn poll(s: &mut State, _tx: &mut Tx) -> bool {
    let version = s.session.core().builder().version();
    if version != s.build_ui.seen {
        s.build_ui.seen = version;
        return true;
    }
    false
}

/// The keys of a chain or polygon draft (Enter finishes, Escape cancels, Backspace removes the last point) and of the
/// exit question. The rest of Build's keys are the registry's (S, B, F9 to F12, Shift+Delete, Ctrl+Delete).
pub fn key(s: &mut State, event: &KeyEvent, _tx: &mut Tx) -> bool {
    if !active(s) || event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    if model(s).question.is_some() {
        match event.key {
            Key::Escape => send(s, Event::Answer(Exit::KeepEditing)),
            Key::Enter => send(s, Event::Answer(Exit::Keep)),
            _ => return false,
        }
        return true;
    }
    if !s.session.core().builder().drafting() {
        return false;
    }
    match event.key {
        Key::Enter => send(s, Event::Finish),
        Key::Escape => send(s, Event::Cancel),
        Key::Backspace => send(s, Event::Back),
        _ => return false,
    }
    true
}

// ---- Structure ------------------------------------------------------------------------------------------------------

/// The Structure panel (`#builder-outliner`): the figure's name and part count, its tree, its fills, and the footer's
/// Snap, Timeline and Fit.
pub fn structure(s: &State, body: El, p: &Palette) -> El {
    let model = model(s);
    if !model.active {
        return body.center().child(text(msg(s, &Msg::new("builderOutliner.pickLineOrCircleInTheToolBar"))).font(SMALL).color(c(p.text_3)).wrap().px(16.0));
    }
    let mut panel = col().absolute(0.0, 0.0).w_full().h_full();
    panel = panel.child(head(s, &model, p));
    let mut tree = el().key("builder-tree").w_full().grow(1.0).min_h(0.0);
    if let Some(empty) = &model.empty {
        tree = tree.child(text(msg(s, empty)).font(SMALL).color(c(p.text_3)).wrap().absolute(12.0, 12.0).w_full().pr(24.0));
    } else {
        tree = tree.child(rows(s, &model, p));
    }
    panel = panel.child(tree).child(footer(s, &model, p));
    body.child(panel)
}

fn head(s: &State, model: &Model, p: &Palette) -> El {
    let parts = model.tree.parts;
    let count = msg(s, &Msg::count("counts.parts", parts as f64));
    let count = if count.starts_with("counts.") { format!("{parts} parts") } else { count };
    let mut line = row().key("builder-head").w_full().h(38.0).px(10.0).gap(7.0).items_center().border_sides([0.0, 0.0, 1.0, 0.0], c(p.line_1))
        .child(ic("person", 16.0, c(p.text_3)));
    let editing = s.build_ui.name.is_some();
    if editing {
        let edit = s.build_ui.name.clone().unwrap_or_default();
        line = line.child(
            text_input(&edit, LABEL).key("builder-name-input").single_line().grow(1.0).min_w(0.0).h(26.0).px(6.0).radius(5.0).fill(c(p.surface)).border(1.0, c(p.accent)).color(c(p.text_1)).caret(c(p.accent), c(p.text_selection))
                .on_edit(|s: &mut State| -> &mut TextEdit { s.build_ui.name.get_or_insert_with(TextEdit::default) })
                .on_input_key(|s: &mut State, event: &KeyEvent, tx: &mut Tx| match event.key {
                    Key::Enter => {
                        let name = s.build_ui.name.take().map(|edit| edit.text.clone()).unwrap_or_default();
                        send(s, Event::Rename(name));
                        tx.blur();
                        true
                    }
                    Key::Escape => {
                        s.build_ui.name = None;
                        tx.blur();
                        true
                    }
                    _ => false,
                }),
        );
    } else {
        let name = if model.name.is_empty() { msg(s, &Msg::new("builderOutliner.newFigure")) } else { model.name.clone() };
        let ink = if model.name.is_empty() { c(p.text_3) } else { c(p.text_1) };
        let started = model.mode == Some(Mode::Edit) || !model.tree.rows.is_empty();
        let mut field = row().key("builder-name").grow(1.0).min_w(0.0).h(26.0).px(6.0).radius(5.0).items_center().hover(c(p.surface_hover))
            .child(text(name.clone()).font(LABEL).color(ink).truncate());
        if started {
            field = field.on_press_tx(move |s: &mut State, tx: &mut Tx| {
                let mut edit = TextEdit::new(&s.session.core().builder().model().name.clone());
                edit.focused = true;
                s.build_ui.name = Some(edit);
                tx.focus("builder-name-input", true);
            });
        }
        line = line.child(field);
    }
    line.child(text(count).font(SMALL).color(c(p.text_3)))
}

fn rows(s: &State, model: &Model, p: &Palette) -> El {
    let count = model.tree.rows.len() + if model.tree.fills.is_empty() { 0 } else { 1 + model.tree.fills.len() };
    let _ = p;
    let list = col().key("builder-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
        count,
        ROW,
        move |s: &State, index: usize| {
            let model = s.session.core().builder().model();
            match model.tree.rows.get(index) {
                Some(row) => format!("builder-row-{}", row.id).into(),
                None => format!("builder-row-at-{index}").into(),
            }
        },
        move |s: &State, index: usize| {
            let p = trial_shell::look::palette();
            let model = s.session.core().builder().model().clone();
            tree_row(s, &model, index, p)
        },
    );
    let _ = s;
    el().key("builder-scroll").w_full().h_full().scroll(rune::ScrollSpec { stick_bottom: false }).child(list)
}

fn tree_row(s: &State, model: &Model, index: usize, p: &Palette) -> El {
    let parts = model.tree.rows.len();
    if index == parts {
        // The fills' header ("POLYGONS · 2").
        return row().w_full().h(ROW).px(8.0).items_center().fill(c(p.surface_sunken)).border_sides([0.0, 0.0, 1.0, 0.0], c(p.line_1))
            .child(text(msg(s, &Msg::new("builderOutliner.polygons")).to_uppercase()).font(SMALL).color(c(p.text_3)))
            .child(el().grow(1.0))
            .child(text(model.tree.fills.len().to_string()).font(SMALL).color(c(p.text_3)));
    }
    if index > parts {
        let fill = &model.tree.fills[index - parts - 1];
        let at = fill.index;
        let words = msg(s, &Msg::new("builderOutliner.fill").with("value", fill.id));
        let mut line = row().key(format!("builder-fill-{}", fill.index)).w_full().h(ROW).pl(30.0).pr(6.0).gap(6.0).items_center()
            .hover(c(p.surface_hover))
            .child(el().size(11.0, 11.0).radius(3.0).fill(crate::ui::rgb(fill.color)).border(1.0, c(p.line_2)))
            .child(text(words).font(SMALL).color(c(p.text_1)).truncate())
            .on_press(move |s: &mut State| send(s, Event::SelectFill(at)));
        if fill.selected {
            line = line.fill(c(p.surface_selected)).border_sides([0.0, 0.0, 0.0, 2.0], c(p.accent));
        }
        return line;
    }
    let part = &model.tree.rows[index];
    let at = part.index;
    let drop = s.build_ui.dragging.and_then(|(_, target)| target).filter(|(target, _)| *target == index).map(|(_, zone)| zone);
    let twisty: El = if part.children {
        el().key(format!("builder-twisty-{}", part.id)).size(13.0, 13.0).center()
            .child(text(if part.folded { "▸" } else { "▾" }).font(SMALL).color(c(p.text_3)))
            .on_press(move |s: &mut State| send(s, Event::Fold(at)))
    } else {
        el().size(13.0, 13.0)
    };
    let mut line = row().key(format!("builder-joint-{}", part.id)).w_full().h(ROW).pl(8.0).pr(6.0).gap(4.0).items_center()
        .hover(c(p.surface_hover))
        .child(el().w(14.0 * f32::from(part.depth)))
        .child(twisty)
        .child(ic(part.kind.icon(), 13.0, if part.selected { c(p.accent) } else { c(p.text_3) }))
        .child(text(label(s, &part.label)).font(SMALL).color(c(p.text_1)).truncate().grow(1.0).min_w(0.0));
    for badge in &part.badges {
        line = line.child(el().px(2.0).radius(3.0).border(1.0, c(p.line_2)).help(msg(s, &Msg::new(badge.title_key()))).child(text(badge.text()).font(SMALL).color(c(p.text_3))));
    }
    if part.selected {
        line = line.fill(c(p.surface_selected)).border_sides([0.0, 0.0, 0.0, 2.0], c(p.accent));
    }
    match drop {
        Some(Zone::Child) => line = line.fill(c(p.accent_soft)).border(1.5, c(p.accent)),
        Some(Zone::Before) => line = line.child(el().absolute(4.0, 0.0).h(2.0).w_full().fill(c(p.accent))),
        Some(Zone::After) => line = line.child(el().absolute(4.0, ROW - 2.0).h(2.0).w_full().fill(c(p.accent))),
        None => {}
    }
    let rows = parts;
    // A press selects (Shift adds); a double press takes the whole branch; a drag past 5 points moves the part.
    line.on_double_press(move |s: &mut State| send(s, Event::SelectBranch(at)))
        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            let y = drag.start_y + drag.dy;
            let offset = (y / ROW).floor() as isize;
            let target = (index as isize + offset).clamp(0, rows.saturating_sub(1) as isize) as usize;
            let within = (y - ROW * offset as f32) / ROW;
            let zone = if within < 0.3 { Zone::Before } else if within > 0.7 { Zone::After } else { Zone::Child };
            match drag.phase {
                Phase::Down => {}
                Phase::Move => {
                    // What the person steers follows the pointer with no spring.
                    tx.instant();
                    if drag.dx.abs() + drag.dy.abs() > 5.0 || s.build_ui.dragging.is_some() {
                        s.build_ui.dragging = Some((index, (target != index).then_some((target, zone))));
                    }
                }
                Phase::Up => {
                    let dragged = s.build_ui.dragging.take();
                    if drag.cancelled() {
                        return;
                    }
                    match dragged {
                        Some((_, Some((target, zone)))) => {
                            let model = s.session.core().builder().model().clone();
                            if let (Some(from), Some(to)) = (model.tree.rows.get(index), model.tree.rows.get(target)) {
                                send(s, Event::Reparent { dragged: from.index, target: to.index, zone });
                            }
                        }
                        Some((_, None)) => {}
                        None => send(s, Event::Select { index: at, toggle: false }),
                    }
                }
            }
        })
}

fn footer(s: &State, model: &Model, p: &Palette) -> El {
    // The Timeline button shows and hides the docked timeline (Build hides it by default).
    let timeline = s.session.core().dock().solution().visible.contains(&trial_shell::core::layout::PanelId::new("timeline"));
    let button = |key: &'static str, icon: &'static str, words: String, on: bool| {
        row().key(key).h(28.0).px(8.0).gap(5.0).grow(1.0).center().radius(7.0)
            .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
            .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
            .child(ic(icon, 14.0, if on { c(p.accent_text) } else { c(p.text_2) }))
            .child(text(words).font(SMALL).color(if on { c(p.text_1) } else { c(p.text_2) }))
    };
    row().key("builder-footer").w_full().h(40.0).px(6.0).gap(4.0).items_center().border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1))
        .child(button("builder-snap", "builder-snap", msg(s, &Msg::new("builderOutliner.snap")), model.aids.snap).help(msg(s, &Msg::new("builderOutliner.smartSnappingAltToBypass"))).on_press(|s: &mut State| send(s, Event::Toggle(Aid::Snap))))
        .child(button("builder-timeline", "timeline", msg(s, &Msg::new("builderOutliner.timeline")), timeline).help(msg(s, &Msg::new(if timeline { "builderMode.hideAnimationTimeline" } else { "builderMode.showAnimationTimeline" }))).on_press(|s: &mut State| s.run(CommandId::PanelToggleTimeline)))
        .child(button("builder-fit", "fit", msg(s, &Msg::new("builderOutliner.fit")), false).help(msg(s, &Msg::new("builderOutliner.fitFigureShift2"))).on_press(|s: &mut State| s.run(CommandId::ZoomSelection)))
}

// ---- The rail -----------------------------------------------------------------------------------------------------

/// Build's rail (`RAIL_TOOLS.rig`) and its quick actions (`.rail-quick`), centred where the docking model puts the rail.
pub fn rail(s: &State, rect: trial_shell::core::layout::Rect, origin: [f32; 2], p: &Palette) -> El {
    let model = model(s);
    let tool_button = |tool: Tool| {
        let on = model.tool == tool;
        el().key(format!("build-tool-{}", tool.icon()))
            .size(40.0, 40.0).radius(12.0).center()
            .fill(if on { c(p.accent) } else { Color::TRANSPARENT })
            .hover(if on { c(p.accent_strong) } else { c(p.surface_hover) })
            .help(msg(s, &tool.label()))
            .child(ic(tool.icon(), 19.0, if on { c(p.text_on_accent) } else { c(p.text_2) }))
            .on_press(move |s: &mut State| send(s, Event::Tool(tool)))
    };
    let quick = |key: &'static str, icon: &'static str, words: &'static str, id: CommandId, on: bool| {
        el().key(key).size(40.0, 34.0).radius(10.0).center()
            .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
            .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
            .help(msg(s, &Msg::new(words)))
            .child(ic(icon, 17.0, if on { c(p.accent_text) } else { c(p.text_2) }))
            .on_press(move |s: &mut State| s.run(id))
    };
    let tools = Tool::RAIL.into_iter().map(tool_button);
    let height = 6.0 + 14.0 + 6.0 + 7.0 * 46.0 + 9.0 + 6.0 * 38.0 + 6.0;
    let centre = rect.y as f32 + rect.h as f32 / 2.0;
    col().key("tool-rail")
        .absolute(rect.x as f32 - origin[0], (centre - height / 2.0).max(rect.y as f32 - 200.0).max(origin[1] + 8.0) - origin[1])
        .w(rect.w as f32)
        .padding(6.0)
        .gap(6.0)
        .items_center()
        .radius(18.0)
        .fill(c(p.surface_raised))
        .border(1.0, c(p.line_1))
        .shadow(4.0, 14.0, Color::BLACK.alpha(0.35))
        .child(el().size(40.0, 14.0).center().child(ic("grip", 14.0, c(p.text_3))))
        .children(tools)
        .child(el().w(28.0).h(1.0).fill(c(p.line_1)))
        .child(quick("rail-branch", "builder-branch", "chrome.wholeBranch", CommandId::ToggleBuilderBranch, model.aids.branch))
        .child(quick("rail-split", "builder-split", "chrome.splitPart", CommandId::SplitSegment, false))
        .child(quick("rail-duplicate", "duplicate", "chrome.duplicateBranch", CommandId::DuplicateBranch, false))
        .child(quick("rail-flip", "flip", "chrome.flipBranchHorizontally", CommandId::MirrorBranch, false))
        .child(quick("rail-flip-vertical", "flip-vertical", "chrome.flipBranchVertically", CommandId::MirrorBranchVertical, false))
        .child(quick("rail-delete", "trash", "chrome.deletePart", CommandId::DeleteSingleSegment, false))
}

// ---- The stage header ---------------------------------------------------------------------------------------------

/// The stage header's Build cluster: the tool's hint or the draft's controls, Edit joints' drag mode, then Static
/// handles, Highlight part and the construction background.
pub fn header(s: &State, p: &Palette) -> Vec<El> {
    let model = model(s);
    let mut items = Vec::new();
    if let Some(draft) = &model.draft {
        items.push(text(msg(s, &draft.count)).font(LABEL).color(c(p.text_1)));
        let finish = if draft.polygon { CommandId::FinishPolygon } else { CommandId::FinishPolygon };
        let _ = finish;
        let mut done = row().key("build-draft-finish").h(26.0).px(10.0).gap(5.0).items_center().radius(13.0)
            .fill(if draft.can_finish { c(p.accent) } else { c(p.control_soft) })
            .child(ic("check", 13.0, if draft.can_finish { c(p.text_on_accent) } else { c(p.text_3) }))
            .child(text(msg(s, &Msg::new("app.finish"))).font(LABEL).color(if draft.can_finish { c(p.text_on_accent) } else { c(p.text_3) }));
        if draft.can_finish {
            done = done.on_press(|s: &mut State| send(s, Event::Finish));
        }
        items.push(done);
        items.push(crate::ui::icon_button("build-draft-cancel", "close", 26.0, 13.0, p).on_press(|s: &mut State| send(s, Event::Cancel)));
    } else if let Some(hint) = &model.hint {
        items.push(
            row().key("build-hint").h(28.0).px(10.0).gap(6.0).items_center().radius(14.0).fill(c(p.surface_sunken))
                .child(ic(hint.icon, 14.0, c(p.accent_text)))
                .child(text(msg(s, &hint.title)).font(LABEL).color(c(p.text_1)))
                .child(text(msg(s, &hint.message)).font(BODY).color(c(p.text_2))),
        );
    }
    if model.tool == Tool::Rig {
        let next = if model.rig_mode == RigMode::Move { RigMode::Rotate } else { RigMode::Move };
        let words = msg(s, &Msg::new(if model.rig_mode == RigMode::Move { "app.moveJoint" } else { "app.rotateBranch" }));
        items.push(
            row().key("rig-mode").h(28.0).px(8.0).gap(6.0).items_center().radius(8.0).hover(c(p.surface_hover)).help(msg(s, &Msg::new("app.rigEditMode")))
                .child(text(msg(s, &Msg::new("app.drag"))).font(BODY).color(c(p.text_3)))
                .child(text(words).font(LABEL).color(c(p.text_1)))
                .child(ic("chevron-down", 12.0, c(p.text_3)))
                .on_press(move |s: &mut State| send(s, Event::RigMode(next))),
        );
    }
    items.push(el().grow(1.0));
    let aid = |key: &'static str, icon: &'static str, words: &'static str, which: Aid, on: bool| {
        el().key(key).size(28.0, 28.0).radius(8.0).center()
            .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
            .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
            .help(msg(s, &Msg::new(words)))
            .child(ic(icon, 15.0, if on { c(p.accent_text) } else { c(p.text_2) }))
            .on_press(move |s: &mut State| send(s, Event::Toggle(which)))
    };
    items.push(aid("builder-static-handles", "pin", "chrome.staticHandles", Aid::StaticHandles, model.aids.static_handles));
    items.push(aid("builder-highlight", "highlight", "chrome.highlightPart", Aid::Highlight, model.aids.highlight));
    items.push(aid("builder-canvas-color", "palette", "chrome.constructionBackground", Aid::Construction, model.aids.construction));
    items
}

// ---- The stage ------------------------------------------------------------------------------------------------------

/// The construction surface: its own colour and a grid of dots, fixed to the stage (the picture pans over it).
pub fn surface(s: &State, width: f32, height: f32, p: &Palette) -> Option<El> {
    if !active(s) || !model(s).aids.construction {
        return None;
    }
    let dot = c(p.construction_dot);
    // Thousands of dots that change only with the stage's size: made once per size and look (`memo`), and drawn from a
    // raster of themselves (`cache`) on the frames where nothing else in the stage changed.
    let dots = rune::memo("construction-dots", (width.to_bits(), height.to_bits(), crate::ui::look_key(s, p)), || {
        let mut shape = Shape::new();
        let (columns, lines) = ((width / PITCH).ceil() as usize, (height / PITCH).ceil() as usize);
        for y in 0..=lines {
            for x in 0..=columns {
                let at = [x as f32 * PITCH + PITCH / 2.0, y as f32 * PITCH + PITCH / 2.0];
                shape = shape.line(at, [at[0] + 0.01, at[1]], 2.0, LineCap::Round, dot);
            }
        }
        canvas(shape).absolute(0.0, 0.0).size(width, height)
    });
    Some(el().key("construction-surface").absolute(0.0, 0.0).w_full().h_full().fill(c(p.surface_construction)).cache().child(dots))
}

/// Whether the construction preview has something to draw over the picture (the highlight guides aside): it is placed in
/// stage points, so while it shows the view runs when the stage pans or zooms (`State::changed`).
pub fn previewing(model: &Model) -> bool {
    model.active && (!model.preview.path.is_empty() || model.preview.band.is_some() || model.preview.circle.is_some())
}

/// The construction preview over the picture: the rubber band, the circle, the chain's or polygon's path and markers,
/// and the snap feedback ("Joint", "Midpoint", "Align", "Length").
pub fn preview(s: &State, width: f32, height: f32, p: &Palette) -> Option<El> {
    let model = model(s);
    let preview = &model.preview;
    // Highlight part (F12): the core gives the guides in stage points.
    let guides = s.session.core().build_highlight();
    if !model.active || (!previewing(&model) && guides.is_empty()) {
        return None;
    }
    let stage = s.session.stage()?;
    let (view, canvas_size) = (stage.view()?, stage.canvas()?);
    let at = |q: [f64; 2]| {
        let p = view.document_to_stage(q, canvas_size, None);
        [p[0] as f32, p[1] as f32]
    };
    let blue = crate::ui::rgb([0x0d, 0x99, 0xff]);
    let (ink, width_px) = match preview.stroke {
        Some(stroke) if stroke.width > 0.0 => (crate::ui::rgb(stroke.color), (stroke.width * view.zoom) as f32),
        _ => (blue, 1.0),
    };
    let mut shape = Shape::new();
    for [a, b] in &guides {
        shape = shape.line([a[0] as f32, a[1] as f32], [b[0] as f32, b[1] as f32], 1.5, LineCap::Round, crate::ui::rgb([0x00, 0x00, 0xff]));
    }
    if preview.path.len() >= 2 {
        let mut points: Vec<[f32; 2]> = preview.path.iter().map(|q| at(*q)).collect();
        if preview.closed {
            points.push(points[0]);
        }
        // Drawn while the pointer moves: one analytic segment per side, never a stroked polyline (tessellated every frame).
        let (width, color) = if preview.stroke.is_some() { (width_px, ink) } else { (1.5, blue) };
        for pair in points.windows(2) {
            shape = shape.line(pair[0], pair[1], width, LineCap::Round, color);
        }
    }
    if let Some((a, b)) = preview.band {
        shape = shape.line(at(a), at(b), width_px.max(1.0), LineCap::Round, ink);
    }
    if let Some((centre, radius)) = preview.circle {
        let centre = at(centre);
        let r = (radius * view.zoom) as f32;
        let ring: Vec<[f32; 2]> = (0..=48).map(|i| {
            let t = i as f32 / 48.0 * std::f32::consts::TAU;
            [centre[0] + r * t.cos(), centre[1] + r * t.sin()]
        }).collect();
        for pair in ring.windows(2) {
            shape = shape.line(pair[0], pair[1], width_px.max(1.0), LineCap::Round, ink);
        }
    }
    for marker in &preview.markers {
        let q = at(*marker);
        shape = shape.line(q, [q[0] + 0.01, q[1]], 9.0, LineCap::Round, blue).line(q, [q[0] + 0.01, q[1]], 6.0, LineCap::Round, Color::WHITE);
    }
    let mut layer = el().key("build-preview").absolute(0.0, 0.0).size(width, height).child(canvas(shape).absolute(0.0, 0.0).size(width, height));
    if let Some(snapped) = preview.snapped
        && let Some(kind) = snapped.kind
    {
        let q = at(snapped.at);
        let orange = crate::ui::rgb([0xee, 0x8a, 0x23]);
        layer = layer.child(el().absolute(q[0] - 5.0, q[1] - 5.0).size(10.0, 10.0).border(2.0, orange))
            .child(el().absolute(q[0] + 10.0, q[1] - 20.0).px(3.0).radius(3.0).fill(Color::WHITE).child(text(kind.words()).font(SMALL).color(crate::ui::rgb([0x91, 0x50, 0x0e]))));
    }
    let _ = p;
    Some(layer)
}

// ---- The exit question ----------------------------------------------------------------------------------------------

/// "Keep changes to <name>?" (edit) or "Add the new figure to the scene?" (create), over the window.
pub fn overlay(s: &State, p: &Palette) -> Option<El> {
    let model = model(s);
    let question = model.question.as_ref()?;
    let edit = question.mode == Mode::Edit;
    let name = label(s, &question.name);
    let title = if edit { msg(s, &Msg::new("builderMode.keepChangesTo").with("name", name.as_str())) } else { msg(s, &Msg::new("builderMode.addTheNewFigureToTheScene")) };
    let choice = |key: &'static str, words: String, detail: String, answer: Exit, primary: bool, danger: bool| {
        let ink = if danger { c(p.danger_text) } else { c(p.text_1) };
        col().key(key).w_full().px(14.0).py(10.0).gap(2.0).radius(10.0)
            .fill(if primary { c(p.surface_selected) } else { Color::TRANSPARENT })
            .hover(if primary { c(p.surface_selected_hover) } else { c(p.surface_hover) })
            .child(text(words).font(LABEL).color(ink))
            .child(text(detail).font(SMALL).color(c(p.text_3)).wrap())
            .on_press(move |s: &mut State| send(s, Event::Answer(answer)))
    };
    let keep = if edit {
        choice("build-exit-update", msg(s, &Msg::new("builderMode.updateFigure")), msg(s, &Msg::new("builderMode.applyTheChangesEveryInstanceOfInThe").with("name", name.as_str())), Exit::Keep, true, false)
    } else {
        choice("build-exit-import", msg(s, &Msg::new("builderMode.importIntoScene")), msg(s, &Msg::new("builderMode.addTheFigureToTheCurrentFrame")), Exit::Keep, true, false)
    };
    let card = col().key("build-exit").w(400.0).padding(16.0).gap(6.0).radius(16.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(8.0, 28.0, Color::BLACK.alpha(0.35))
        .child(text(title).font(TITLE).color(c(p.text_1)).pb(6.0))
        .child(keep)
        .child(choice("build-exit-discard", msg(s, &Msg::new("builderMode.discardChanges")), msg(s, &Msg::new("builderMode.undoEverythingDoneInTheBuilder")), Exit::Discard, false, true))
        .child(row().w_full().pt(6.0).child(el().grow(1.0)).child(
            row().key("build-exit-keep").h(32.0).px(14.0).radius(16.0).center().border(1.0, c(p.line_2)).hover(c(p.surface_hover))
                .child(text(msg(s, &Msg::new("builderMode.keepEditing"))).font(LABEL).color(c(p.text_1)))
                .on_press(|s: &mut State| send(s, Event::Answer(Exit::KeepEditing))),
        ));
    Some(el().key("build-exit-scrim").absolute(0.0, 0.0).w_full().h_full().fill(Color::BLACK.alpha(0.28)).center().child(card))
}
