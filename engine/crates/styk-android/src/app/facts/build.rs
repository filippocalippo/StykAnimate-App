//! The `build` section: Build's session, Structure's window of rows, the overlay over the stage in stage points, the selected
//! part's rig, the long press's menu and Test rig.

use styk_core::actions::Pressed;
use styk_core::builder::{rig, Mode, RigMode, Tool};
use styk_core::i18n::Presentation;

use super::Sources;
use crate::wire::{Rec, Writer};

fn tool(tool: Tool) -> u8 {
    match tool {
        Tool::Rig => 0,
        Tool::Select => 1,
        Tool::Line => 2,
        Tool::Chain => 3,
        Tool::Circle => 4,
        Tool::Polygon => 5,
        Tool::Hand => 6,
    }
}

fn rgb(color: [u8; 3]) -> i32 {
    (i32::from(color[0]) << 16) | (i32::from(color[1]) << 8) | i32::from(color[2])
}

fn points(rec: &mut Rec<'_>, name: &str, points: &[[f64; 2]]) {
    rec.list(name, points.len(), |i, point| { point.f64("x", points[i][0]).f64("y", points[i][1]).bool("on", false); });
}

fn lines(rec: &mut Rec<'_>, name: &str, lines: &[[[f64; 2]; 2]]) {
    rec.list(name, lines.len(), |i, line| { let [a, b] = lines[i]; line.f64("x1", a[0]).f64("y1", a[1]).f64("x2", b[0]).f64("y2", b[1]); });
}

/// A rig row as one line of its section.
struct RigLine {
    kind: u8,
    depth: u8,
    id: String,
    label: String,
    text: String,
    number: f64,
    unit: &'static str,
    min: f64,
    max: f64,
    on: bool,
    description: String,
    options: Vec<(String, String, &'static str)>,
}

fn flatten(p: &Presentation, rows: &[rig::Row], depth: u8, out: &mut Vec<RigLine>) {
    let line = |kind: u8| RigLine { kind, depth, id: String::new(), label: String::new(), text: String::new(), number: f64::NAN, unit: "", min: f64::NAN, max: f64::NAN, on: false, description: String::new(), options: Vec::new() };
    for row in rows {
        match row {
            rig::Row::Number { id, label, value, unit, min, max, description } => out.push(RigLine { id: id.to_string(), label: p.label(label), number: *value, unit, min: *min, max: *max, description: description.as_ref().map(|d| p.text(d)).unwrap_or_default(), ..line(1) }),
            rig::Row::Select { id, label, value, options, description } => out.push(RigLine {
                id: id.to_string(), label: p.text(label), text: value.to_string(), description: description.as_ref().map(|d| p.text(d)).unwrap_or_default(),
                options: options.iter().map(|option| (option.value.to_string(), p.text(&option.label), "")).collect(), ..line(2)
            }),
            rig::Row::Switch { id, label, on, tip } => out.push(RigLine { id: id.to_string(), label: p.text(label), on: *on, description: tip.as_ref().map(|t| p.text(t)).unwrap_or_default(), ..line(3) }),
            rig::Row::Item { label, value, pick, action } => out.push(RigLine { id: pick.id().to_string(), label: p.text(label), text: p.label(value), description: p.text(action), ..line(4) }),
            rig::Row::Actions { label, items } => out.push(RigLine {
                label: p.text(label), options: items.iter().map(|item| (item.id.id().to_string(), p.text(&item.label), item.icon)).collect(), ..line(5)
            }),
            rig::Row::Meta(text) => out.push(RigLine { text: p.text(text), ..line(6) }),
            rig::Row::Group { title, rows } => {
                out.push(RigLine { label: p.label(title), ..line(7) });
                flatten(p, rows, depth.saturating_add(1), out);
            }
        }
    }
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let core = &host.core;
    let p = core.presentation();
    let builder = core.builder();
    let model = builder.model();
    let window = sources.state.structure;
    let overlay = core.build_overlay();
    // Folding a parent can remove the entire final page. Never strand Structure beyond its last row.
    let count = (window.rows as usize).max(1);
    let last = model.tree.rows.len().saturating_sub(1) / count * count;
    let first = if window.first_row as usize >= model.tree.rows.len() { last } else { window.first_row as usize };
    let rows: Vec<_> = model.tree.rows.iter().skip(first).take(count).collect();
    let hint = model.hint.as_ref();
    let draft = model.draft.as_ref();
    let rig_sections: Vec<(&rig::Section, Vec<RigLine>)> = model.rig.as_ref().map(|panel| panel.sections.iter().map(|section| {
        let mut lines = Vec::new();
        flatten(&p, &section.rows, 0, &mut lines);
        (section, lines)
    }).collect()).unwrap_or_default();
    // The long press's menu, while it is Build's.
    let menu = core.stage_actions().filter(|_| builder.active());
    let menu_on = menu.map_or(0, |actions| match actions.pressed {
        Pressed::Joint { .. } => 1,
        Pressed::Part { .. } => 2,
        Pressed::Several => 3,
        Pressed::Fill { .. } => 4,
        Pressed::Empty | Pressed::Figure { .. } => 5,
    });
    let menu_actions = menu.map(|actions| actions.actions.as_slice()).unwrap_or(&[]);
    let test = model.test.as_deref();
    let mut root = writer.root("Build");
    root.bool("active", model.active)
        .u8("mode", match model.mode { Some(Mode::Edit) => 1, Some(Mode::Create) => 2, None => 0 })
        .str("name", &model.name)
        .u32("parts", model.tree.parts as u32)
        .u32("rows", model.tree.rows.len() as u32)
        .u32("first_row", first as u32)
        .list("structure", rows.len(), |i, rec| {
            let row = rows[i];
            let badges: String = row.badges.iter().map(|badge| badge.text()).collect();
            rec.u32("index", row.index as u32).f64("id", row.id).u16("depth", row.depth).u8("kind", row.kind as u8).str("icon", row.kind.icon()).str("label", &p.label(&row.label))
                .bool("children", row.children).bool("folded", row.folded).bool("selected", row.selected || model.selected_branch_rows.contains(&(first + i))).str("badges", &badges);
        })
        .list("fills", model.tree.fills.len(), |i, rec| {
            let fill = &model.tree.fills[i];
            rec.u32("index", fill.index as u32).f64("id", fill.id).i32("color", rgb(fill.color)).bool("selected", fill.selected);
        })
        .str("empty", &model.empty.as_ref().map(|empty| p.text(empty)).unwrap_or_default())
        .u8("tool", tool(model.tool))
        .u8("rig_mode", u8::from(model.rig_mode == RigMode::Rotate))
        .bool("snap", model.aids.snap)
        .bool("branch", model.aids.branch)
        .bool("static_handles", model.aids.static_handles)
        .bool("highlight", model.aids.highlight)
        .bool("construction", model.aids.construction)
        .bool("timeline", model.aids.timeline)
        .i32("construction_color", model.construction_color.map_or(-1, rgb))
        .str("hint_icon", hint.map_or("", |hint| hint.icon))
        .str("hint_title", &hint.map(|hint| p.text(&hint.title)).unwrap_or_default())
        .str("hint_message", &hint.map(|hint| p.text(&hint.message)).unwrap_or_default())
        .bool("hint_cancel", hint.is_some_and(|hint| hint.cancel))
        .u8("draft", draft.map_or(0, |draft| if draft.polygon { 2 } else { 1 }))
        .str("draft_count", &draft.map(|draft| p.text(&draft.count)).unwrap_or_default())
        .bool("draft_can_finish", draft.is_some_and(|draft| draft.can_finish))
        .u8("question", model.question.as_ref().map_or(0, |question| if question.mode == Mode::Edit { 1 } else { 2 }))
        .str("question_name", &model.question.as_ref().map(|question| p.label(&question.name)).unwrap_or_default())
        .i32("selected", model.selected.map_or(-1, |part| part as i32))
        .u32("selected_parts", model.selected_parts.len() as u32)
        .bool("can_paste", model.can_paste)
        .u8("pick", model.pick.map_or(0, |pick| match pick { rig::Pick::Connect => 1, rig::Pick::Start => 2, rig::Pick::End => 3, rig::Pick::Driver => 4 }))
        .u8("placing", model.placing.map_or(0, |branch| if branch { 2 } else { 1 }));
    points(&mut root, "path", &overlay.path);
    root.bool("closed", overlay.closed);
    points(&mut root, "band", overlay.band.as_ref().map_or(&[][..], |band| &band[..]));
    let circle = overlay.circle.unwrap_or(([0.0, 0.0], -1.0));
    root.f64("circle_x", circle.0[0]).f64("circle_y", circle.0[1]).f64("circle_r", circle.1);
    points(&mut root, "markers", &overlay.markers);
    root.i32("stroke_color", overlay.stroke.map_or(-1, |stroke| rgb(stroke.0))).f64("stroke_width", overlay.stroke.map_or(0.0, |stroke| stroke.1));
    let snapped = overlay.snapped.unwrap_or(([0.0, 0.0], ""));
    root.str("snapped", snapped.1).f64("snapped_x", snapped.0[0]).f64("snapped_y", snapped.0[1]);
    lines(&mut root, "highlight_lines", &overlay.highlight);
    points(&mut root, "connector", overlay.connector.as_ref().map_or(&[][..], |connector| &connector[..]));
    points(&mut root, "rings", &overlay.rings);
    lines(&mut root, "driven", &overlay.driven);
    points(&mut root, "marks", &overlay.selected);
    root.u32("rig_part", model.rig.as_ref().map_or(0, |panel| panel.segment))
        .list("rig", rig_sections.len(), |i, rec| {
            let (section, lines) = &rig_sections[i];
            rec.str("id", section.id).str("title", &p.text(&section.title)).bool("open", section.open).bool("hidden", section.hidden).list("rows", lines.len(), |j, row| {
                let line = &lines[j];
                row.u8("kind", line.kind).u8("depth", line.depth).str("id", &line.id).str("label", &line.label).str("text", &line.text).f64("number", line.number).str("unit", line.unit)
                    .f64("min", line.min).f64("max", line.max).bool("on", line.on).str("description", &line.description)
                    .list("options", line.options.len(), |k, option| { let (value, label, icon) = &line.options[k]; option.str("value", value).str("label", label).str("icon", icon); });
            });
        })
        .list("menu", menu_actions.len(), |i, rec| {
            let action = &menu_actions[i];
            rec.str("command", action.id.id()).str("label", &p.text(&styk_core::i18n::Msg::new(action.label))).str("icon", action.icon.unwrap_or("")).bool("enabled", action.enabled);
        })
        .u8("menu_on", menu_on)
        .f64("menu_x", menu.map_or(0.0, |actions| actions.at[0]))
        .f64("menu_y", menu.map_or(0.0, |actions| actions.at[1]))
        .bool("test", test.is_some())
        .str("test_name", &test.map(|test| p.label(&test.name)).unwrap_or_default())
        .f64("test_joint", test.map_or(0.0, |test| test.selected))
        .f64("test_value", test.map_or(0.0, |test| test.value))
        .bool("test_slide", test.is_some_and(|test| test.slide))
        .f64("test_max", test.map_or(0.0, |test| test.max))
        .f64("test_angle", test.map_or(0.0, |test| test.angle))
        .bool("test_angle_enabled", test.is_some_and(|test| test.angle_enabled))
        .str("test_close", &test.map(|test| p.text(&test.close)).unwrap_or_default())
        .list("test_joints", test.map_or(0, |test| test.joints.len()), |i, rec| {
            let joint = &test.expect("counted").joints[i];
            rec.f64("id", joint.id).str("label", &p.label(&joint.label));
        })
        .list("test_handles", overlay.test.len(), |i, rec| {
            let ((at, selected), id) = (overlay.test[i], test.and_then(|test| test.handles.get(i)).map_or(0.0, |handle| handle.id));
            rec.f64("id", id).f64("x", at[0]).f64("y", at[1]).bool("selected", selected);
        })
        .done();
}
