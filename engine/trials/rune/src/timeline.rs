//! The timeline: its header (the mode, Add frame, the transport, the time, the view's controls) and the sheet (the
//! layer names, the ruler, the exposures, the playhead), drawn from the core's timeline model and its own geometry.
//! Scrubbing, scrolling, selecting a layer and the transport are the core's commands.

use crate::State;
use crate::ui::{BODY, LABEL, SMALL, TITLE, c, ic, icon_button, icon_toggle, label, segmented};
use rune::{Color, Drag, El, Phase as DragPhase, Tx, WheelEvent, el, row, text};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::settings::TimelineMode;
use trial_shell::core::timeline::transport::State as Transport;
use trial_shell::core::timeline::{Event, Modifiers, Payload, Phase};
use trial_shell::look::Palette;

fn timecode(tick: f64, fps: f64) -> String {
    let per = fps.round().max(1.0) as u64;
    let frame = tick.floor().max(0.0) as u64;
    let seconds = frame / per;
    format!("{:02}:{:02}:{:02}", seconds / 60, seconds % 60, frame % per)
}

pub fn header(s: &State, p: &Palette) -> El {
    let model = s.session.core().timeline().model();
    let playing = !matches!(model.transport.state, Transport::Paused);
    let advanced = model.mode == TimelineMode::Advanced;
    let modes = ["Simple".to_string(), "Advanced".to_string()];
    let play = el().key("play").size(34.0, 34.0).radius(17.0).center().fill(c(p.surface_selected)).hover(c(p.surface_selected_hover))
        .on_press(|s: &mut State| s.run(CommandId::Play))
        .child(ic(if playing { "pause" } else { "play" }, 16.0, c(p.text_1)));
    let add = row().key("add-frame").h(30.0).px(10.0).gap(6.0).items_center().radius(15.0).hover(c(p.surface_hover))
        .on_press(|s: &mut State| s.run(CommandId::AddFrame))
        .child(ic("plus", 15.0, c(p.text_1)))
        .child(text("Add frame").font(TITLE).color(c(p.text_1)));
    let global = |id: CommandId| move |s: &mut State| s.timeline(id, Payload::GlobalNavigation);
    row().w_full().h_full().px(12.0).gap(4.0).items_center()
        .child(segmented("timeline-mode", &modes, usize::from(advanced), 76.0, 30.0, None, p, |s, index| {
            s.timeline(if index == 1 { CommandId::TimelineAdvanced } else { CommandId::TimelineSimple }, Payload::None);
        }))
        .child(el().w(8.0))
        .child(add)
        .child(el().grow(1.0))
        .child(icon_button("first", "first", 30.0, 16.0, p).on_press(global(CommandId::FirstFrame)))
        .child(icon_button("previous", "previous", 30.0, 16.0, p).on_press(global(CommandId::PreviousFrame)))
        .child(play)
        .child(icon_button("next", "next", 30.0, 16.0, p).on_press(global(CommandId::NextFrame)))
        .child(icon_toggle("loop", "loop", model.transport.looping, 30.0, p).on_press(|s: &mut State| s.timeline(CommandId::ToggleLoop, Payload::None)))
        .child(el().w(10.0))
        .child(text(timecode(model.tick, model.fps)).font(TITLE).color(c(p.text_1)))
        .child(el().w(6.0))
        .child(text(format!("{:.0} fps", model.fps)).font(BODY).color(c(p.text_3)))
        .child(el().grow(1.0))
        .child(text(format!("{} / {}", model.tick.floor() as i64 + 1, model.total.max(1))).font(BODY).color(c(p.text_3)))
        .child(el().w(8.0))
        .child(icon_button("timeline-zoom", "zoom", 30.0, 15.0, p))
        .child(icon_button("timeline-fit", "maximize", 30.0, 15.0, p))
        .child(el().size(1.0, 20.0).fill(c(p.line_1)))
        .child(row().key("auto-key").h(30.0).px(8.0).gap(6.0).items_center().radius(15.0).hover(c(p.surface_hover)).on_press(|s: &mut State| s.run(CommandId::ToggleAutoKey)).child(ic("circle", 12.0, c(p.text_2))).child(text("Auto key").font(LABEL).color(c(p.text_1))))
        .child(icon_button("onion", "onion", 30.0, 16.0, p).on_press(|s: &mut State| s.run(CommandId::ToggleOnion)))
        .child(icon_button("audio", "music", 30.0, 16.0, p))
        .child(icon_button("timeline-more", "more", 30.0, 16.0, p))
}

/// The sheet's size in points, from the docking model: the group that shows the timeline, less its header.
pub fn size(s: &State) -> Option<[f64; 2]> {
    let dock = s.session.core().dock();
    let group = dock.layout().groups().into_iter().find(|group| group.tabs.get(group.active).is_some_and(|tab| tab.kind == "timeline"))?;
    let rect = dock.solution().groups.get(&group.id)?;
    Some([rect.w, (rect.h - f64::from(crate::dock::HEADER)).max(0.0)])
}

/// `size` is the body's size in points: the core's geometry is told it, and answers which rows and frames fit.
pub fn body(s: &State, body: El, size: [f32; 2], p: &Palette) -> El {
    let model = s.session.core().timeline().model();
    let g = &model.geometry;
    let (names, ruler, frame) = (g.label_width as f32, g.ruler_height as f32, g.tick_width as f32);
    let scroll_x = g.scroll_x as f32;
    let x_of = |tick: f32| names + tick * frame - scroll_x;

    let mut sheet = body
        .on_wheel(|s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
            let geometry = &s.session.core().timeline().model().geometry;
            let sideways = wheel.mods.shift || wheel.dx.abs() > wheel.dy.abs();
            let (dx, dy) = if sideways { (f64::from(wheel.dx + if wheel.mods.shift { wheel.dy } else { 0.0 }), 0.0) } else { (0.0, f64::from(wheel.dy)) };
            let (x, y) = (geometry.scroll_x - dx, geometry.scroll_y - dy);
            s.send(Command::Timeline(Event::Scroll { x, y }));
            true
        });

    // The rows: the two system rows (the camera and the scene) and the layers, where the geometry puts them.
    let ticks = g.ticks();
    for layer in &model.layers {
        let y = g.row_y(layer.index, model.row_count) as f32;
        let height = g.row_size(layer.index) as f32;
        if y + height < ruler || y > size[1] {
            continue;
        }
        let active = layer.id == model.active_layer;
        let system = layer.index < 2;
        let id = layer.id.clone();
        let fill = if active { c(p.surface_selected) } else if layer.index % 2 == 1 { c(p.sheet_row_alt) } else { Color::TRANSPARENT };
        let ink = if layer.hidden { c(p.text_disabled) } else if active { c(p.text_1) } else if system { c(if layer.index == 0 { p.tint_camera_ink } else { p.tint_select_ink }) } else { c(p.text_2) };
        let glyph = if layer.index == 0 { "camera" } else if layer.index == 1 { "scene" } else if layer.folder { "folder" } else { "circle" };
        let mut name = row().key(format!("layer-{}", layer.id)).absolute(0.0, y).size(names, height).pl(14.0 + layer.depth as f32 * 14.0).pr(10.0).gap(8.0).items_center().fill(fill)
            .child(ic(glyph, if system { 14.0 } else { 9.0 }, if active { c(p.accent) } else { ink }))
            .child(text(label(s, &layer.name)).font(if system { LABEL } else { BODY }).color(ink).truncate())
            .child(el().grow(1.0))
            .child(ic(if layer.hidden { "eye-off" } else { "eye" }, 14.0, c(p.text_3)))
            .child(ic(if layer.locked { "lock" } else { "unlock" }, 14.0, c(p.text_3)));
        if !system {
            name = name.on_press(move |s: &mut State| s.timeline(CommandId::TimelineSelectLayer, Payload::Layer { id: id.clone(), modifiers: Modifiers::default() }));
        }
        let spans = layer.exposures.iter().map(|exposure| {
            let left = x_of(exposure.tick as f32).max(names);
            let right = x_of(exposure.end as f32);
            let color = if exposure.empty { c(p.sheet_cell_blank) } else if layer.index == 0 { c(p.sheet_camera_tint) } else if layer.index == 1 { c(p.sheet_scene_tint) } else { c(p.sheet_span) };
            el().absolute(left + 1.0, y + 4.0).size((right - left - 2.0).max(1.0), height - 8.0).radius(4.0).fill(color)
        });
        sheet = sheet.child(el().key(format!("lane-{}", layer.id)).absolute(names, y).size((size[0] - names).max(0.0), height).fill(fill)).children(spans).child(name);
    }

    // The header of the names and the ruler, over the rows.
    let numbers = (ticks.start..ticks.end.min(model.total + 60)).filter(|tick| (tick + 1) % 5 == 0 || *tick == 0).map(|tick| {
        el().absolute(x_of(tick as f32) - 10.0, 0.0).size(frame + 20.0, ruler).center().child(text((tick + 1).to_string()).font(SMALL).color(c(p.text_3)))
    });
    let end = x_of(model.total as f32);
    sheet = sheet
        .child(el().key("ruler").absolute(names, 0.0).size((size[0] - names).max(0.0), ruler).fill(c(p.surface)).children(numbers))
        .child(el().key("sheet-end").absolute(end, ruler).size(1.0, (size[1] - ruler).max(0.0)).fill(c(p.sheet_end)))
        .child(
            row().key("layers-head").absolute(0.0, 0.0).size(names, ruler).px(14.0).gap(4.0).items_center().fill(c(p.surface))
                .child(text("Layers").font(SMALL).color(c(p.text_3)))
                .child(el().grow(1.0))
                .child(icon_button("layer-add", "plus", 24.0, 14.0, p))
                .child(icon_button("layer-filter", "filter", 24.0, 14.0, p))
                .child(icon_button("layer-search", "search", 24.0, 14.0, p)),
        )
        .child(el().absolute(0.0, ruler - 1.0).size(size[0], 1.0).fill(c(p.line_1)))
        .child(el().absolute(names - 1.0, 0.0).size(1.0, size[1]).fill(c(p.line_1)));

    // The playhead: where the frame on show is. It moves on the frame of the scrub, with no motion of its own.
    let x = x_of(model.tick.floor() as f32) + frame / 2.0;
    if x >= names - 1.0 {
        sheet = sheet
            .child(el().key("playhead-line").absolute(x - 0.75, ruler - 6.0).size(1.5, (size[1] - ruler + 6.0).max(0.0)).fill(c(p.sheet_playhead)))
            .child(el().key("playhead-tab").absolute(x - 16.0, 6.0).size(32.0, 20.0).radius(6.0).center().fill(c(p.sheet_playhead_tab)).child(text((model.tick.floor() as i64 + 1).to_string()).font(SMALL).color(c(p.sheet_playhead_ink))));
    }

    // Scrubbing: a press on the ruler or the frames moves the playhead, and it follows the drag. The core keeps the
    // newest target and shows each frame as it arrives.
    sheet.child(
        el().key("scrub").absolute(names, 0.0).size((size[0] - names).max(0.0), size[1]).on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let phase = match drag.phase {
                DragPhase::Down => Phase::Begin,
                DragPhase::Move => Phase::Move,
                DragPhase::Up => Phase::End,
            };
            let x = f64::from(names + drag.x);
            s.timeline(CommandId::TimelineScrub, Payload::Scrub { phase, x });
        }),
    )
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(_s: &mut State, _tx: &mut rune::Tx) -> bool {
    false
}

/// A key nobody above took. True when this part used it.
pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    false
}
