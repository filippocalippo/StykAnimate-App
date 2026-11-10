//! The timeline's header in three clusters that never touch (`timeline-header.mjs`): the mode and Add frame; the
//! transport, the readout (Go to frame) and the rate; the view tools (zoom, Fit, Tall), Auto key, onion skins, audio
//! and the More menu.

use super::{Gesture, edit, timecode, words};
use crate::State;
use crate::ui::{LABEL, SMALL, TITLE, c, ic, segmented};
use rune::{Color, Drag, El, Phase as DragPhase, PopupItem, PopupMenu, Tx, el, row, text, text_input};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::settings::TimelineMode;
use trial_shell::core::timeline::geometry::ZOOM;
use trial_shell::core::timeline::transport::State as Transport;
use trial_shell::core::timeline::{Edit, Event, Payload};
use trial_shell::look::Palette;

/// The zoom slider's width (`.tl-zoom > .ui-slider`).
const SLIDER: f32 = 88.0;

/// A 30 pt icon button (`ui-icon-button`), quiet until hovered.
fn button(key: &str, name: &str, p: &Palette) -> El {
    el().key(key).size(30.0, 30.0).radius(8.0).center().hover(c(p.surface_hover)).child(ic(name, 16.0, c(p.text_2)))
}

/// A toggle that fills while on (Loop, the playback range, Onion).
fn toggle(key: &str, name: &str, on: bool, p: &Palette) -> El {
    el().key(key)
        .size(30.0, 30.0)
        .radius(8.0)
        .center()
        .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
        .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
        .child(ic(name, 16.0, if on { c(p.text_1) } else { c(p.text_2) }))
}

fn zoom_at(x: f32) -> f64 {
    // The slider is logarithmic: each step of the hand is the same proportion of zoom.
    let t = f64::from((x / SLIDER).clamp(0.0, 1.0));
    (ZOOM.0.ln() + t * (ZOOM.1.ln() - ZOOM.0.ln())).exp()
}

fn slider_x(zoom: f64) -> f32 {
    (((zoom.ln() - ZOOM.0.ln()) / (ZOOM.1.ln() - ZOOM.0.ln())).clamp(0.0, 1.0) as f32) * SLIDER
}

pub fn header(s: &State, p: &Palette) -> El {
    let model = s.session.core().timeline().model();
    let playing = !matches!(model.transport.state, Transport::Paused);
    let advanced = model.mode == TimelineMode::Advanced;
    let global = |id: CommandId| move |s: &mut State| s.timeline(id, Payload::GlobalNavigation);

    // ---- The start: the mode and Add frame ----
    let modes = [words(s, "timeline.simple"), words(s, "timeline.advanced")];
    let add = row()
        .key("add-frame")
        .h(30.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover(c(p.surface_hover))
        .on_press(|s: &mut State| s.run(CommandId::AddFrame))
        .child(ic("plus", 15.0, c(p.text_1)))
        .child(text(words(s, "timeline.addFrame")).font(TITLE).color(c(p.text_1)));
    let start = row()
        .grow(1.0)
        .gap(8.0)
        .items_center()
        .child(segmented("timeline-mode", &modes, usize::from(advanced), 72.0, 30.0, None, p, |s, index| {
            s.timeline(if index == 1 { CommandId::TimelineAdvanced } else { CommandId::TimelineSimple }, Payload::None);
        }))
        .child(add);

    // ---- The transport ----
    let play = el()
        .key("play")
        .size(34.0, 34.0)
        .radius(17.0)
        .center()
        .fill(c(p.control_soft))
        .hover(c(p.control_soft_hover))
        .on_press(|s: &mut State| s.run(CommandId::Play))
        .child(ic(if playing { "pause" } else { "play" }, 16.0, c(p.text_1)));
    let range = model.transport.range;
    let range_button = toggle("playback-range", "stretch-horizontal", range.is_some(), p).on_press_tx(|s: &mut State, tx: &mut Tx| {
        let (first, last) = s.session.core().view_state().range().first().zip(s.session.core().view_state().range().last()).unwrap_or((0, 0));
        let has = s.session.core().timeline().model().transport.range.is_some();
        let menu = PopupMenu::new()
            .item(PopupItem::new("selected", super::words(s, "timeline.playbackRange")).enabled(last > first))
            .item(PopupItem::new("clear", crate::ui::msg(s, &trial_shell::core::i18n::Msg::new("common.clear"))).enabled(has));
        tx.popup_menu(menu, "playback-range", move |s: &mut State, picked, _tx| match picked {
            Some("selected") => s.timeline(CommandId::TimelinePlaybackRange, Payload::Range { first: first as f64 + 1.0, last: last as f64 + 1.0 }),
            Some("clear") => {
                let total = f64::from(s.session.core().timeline().model().total.max(1));
                s.timeline(CommandId::TimelinePlaybackRange, Payload::Range { first: 1.0, last: total });
            }
            _ => {}
        });
    });
    let readout = if s.timeline_ui.goto_open {
        text_input(&s.timeline_ui.goto, TITLE)
            .key("goto-field")
            .single_line()
            .w(64.0)
            .h(28.0)
            .px(6.0)
            .radius(6.0)
            .fill(c(p.surface_sunken))
            .color(c(p.text_1))
            .on_edit(|s: &mut State| &mut s.timeline_ui.goto)
            .on_submit(|s: &mut State, tx: &mut Tx| {
                if let Ok(frame) = s.timeline_ui.goto.text.trim().parse::<f64>() {
                    s.timeline(CommandId::TimelineGoToFrame, Payload::Number(frame));
                }
                s.timeline_ui.goto_open = false;
                tx.blur();
            })
    } else {
        row()
            .key("readout")
            .h(28.0)
            .px(6.0)
            .ml(4.0)
            .radius(6.0)
            .items_center()
            .hover(c(p.surface_hover))
            .on_press(|s: &mut State| {
                let frame = s.session.core().timeline().model().tick.floor() as i64 + 1;
                let mut field = TextEdit::new(frame.to_string());
                field.anchor = 0;
                field.focus = field.text.len();
                field.focused = true;
                s.timeline_ui.goto = field;
                s.timeline_ui.goto_open = true;
            })
            // The time follows the playhead on every frame without the view (`super::Follow`).
            .child(text(timecode(model.tick, model.fps)).live_text(&s.timeline_ui.follow.readout).font(TITLE.features("'tnum' 1")).color(c(p.text_1)))
    };
    let fps = if s.timeline_ui.fps_open {
        text_input(&s.timeline_ui.fps, SMALL)
            .key("fps-field")
            .single_line()
            .w(36.0)
            .h(22.0)
            .px(4.0)
            .radius(4.0)
            .fill(c(p.surface_sunken))
            .color(c(p.text_1))
            .on_edit(|s: &mut State| &mut s.timeline_ui.fps)
            .on_submit(|s: &mut State, tx: &mut Tx| {
                if let Ok(fps) = s.timeline_ui.fps.text.trim().parse::<f64>() {
                    if fps > 0.0 {
                        s.timeline(CommandId::TimelineSetFps, Payload::Number(fps));
                    }
                }
                s.timeline_ui.fps_open = false;
                tx.blur();
            })
    } else {
        el().key("fps")
            .h(22.0)
            .px(4.0)
            .radius(4.0)
            .center()
            .hover(c(p.surface_sunken))
            .on_press(|s: &mut State| {
                let fps = s.session.core().timeline().model().fps;
                let mut field = TextEdit::new(format!("{}", (fps * 100.0).round() / 100.0));
                field.anchor = 0;
                field.focus = field.text.len();
                field.focused = true;
                s.timeline_ui.fps = field;
                s.timeline_ui.fps_open = true;
            })
            .child(text(format!("{}", (model.fps * 100.0).round() / 100.0)).font(SMALL.features("'tnum' 1")).color(c(p.text_3)))
    };
    let transport = row()
        .gap(2.0)
        .items_center()
        .child(button("first", "first", p).on_press(global(CommandId::FirstFrame)))
        .child(button("previous", "previous", p).on_press(global(CommandId::PreviousFrame)))
        .child(el().w(2.0))
        .child(play)
        .child(el().w(2.0))
        .child(button("next", "next", p).on_press(global(CommandId::NextFrame)))
        .child(el().w(4.0))
        .child(toggle("loop", "loop", model.transport.looping, p).on_press(|s: &mut State| s.timeline(CommandId::ToggleLoop, Payload::None)))
        .child(range_button)
        .child(readout)
        .child(row().items_center().gap(2.0).pr(6.0).child(fps).child(text(crate::ui::msg(s, &trial_shell::core::i18n::Msg::new("app.valueFps").with("value", "")).trim().to_string()).font(SMALL).color(c(p.text_3))));

    // ---- The end: the view tools, then Auto key, Onion, Audio and More ----
    let zoom = model.geometry.tick_width;
    let thumb = slider_x(zoom);
    let slider = el()
        .key("timeline-zoom")
        // The thumb is under the hand: it follows the pointer on the frame of the input.
        .instant_changes()
        .size(SLIDER, 24.0)
        .on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            s.timeline_ui.gesture = if drag.phase == DragPhase::Up { Gesture::None } else { Gesture::Zoom };
            s.send(Command::Timeline(Event::Zoom { tick_width: zoom_at(drag.x), anchor: None }));
        })
        .child(el().absolute(0.0, 10.0).size(SLIDER, 4.0).radius(2.0).fill(c(p.slider_track)))
        .child(el().absolute(0.0, 10.0).size(thumb, 4.0).radius(2.0).fill(c(p.slider_fill)))
        .child(el().absolute((thumb - 7.0).clamp(0.0, SLIDER - 14.0), 5.0).size(14.0, 14.0).radius(7.0).fill(c(p.slider_thumb)).border(1.0, c(p.line_2)));
    let tools = row()
        .gap(2.0)
        .items_center()
        .pr(8.0)
        .mr(4.0)
        .child(el().size(18.0, 30.0).center().child(ic("zoom-out", 15.0, c(p.text_3))))
        .child(slider)
        .child(el().w(4.0))
        .child(button("timeline-fit", "fit", p).on_press(|s: &mut State| s.send(Command::Timeline(Event::Fit))))
        .child(button("timeline-tall", "panel-bottom", p).on_press(|s: &mut State| s.run(CommandId::TimelineTall)));
    let auto_key = model.auto_key;
    let auto = row()
        .key("auto-key")
        .h(30.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover(c(p.surface_hover))
        .on_press(|s: &mut State| s.run(CommandId::ToggleAutoKey))
        .child(if auto_key {
            el().size(8.0, 8.0).radius(4.0).fill(c(p.danger_dot)).shadow(0.0, 6.0, c(p.danger_soft))
        } else {
            el().size(8.0, 8.0).radius(4.0).border(1.5, c(p.text_2)).opacity(0.7)
        })
        .child(text(words(s, "timeline.autoKey")).font(LABEL).color(if auto_key { c(p.danger_text) } else { c(p.text_1) }));
    let onion = model.onion;
    let onion_split = row()
        .items_center()
        .child(toggle("onion", "onion", onion.on, p).on_press(|s: &mut State| s.run(CommandId::ToggleOnion)))
        .child(
            el().key("onion-more")
                .size(18.0, 30.0)
                .radius(6.0)
                .center()
                .hover(c(p.surface_hover))
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                    let count = |n: u32, now: u32, side: &str| PopupItem::new(format!("{side}{n}"), n.to_string()).checked(n == now);
                    let before = PopupMenu::new().items((0..=5).map(|n| count(n, onion.before, "b")));
                    let after = PopupMenu::new().items((0..=5).map(|n| count(n, onion.after, "a")));
                    let menu = PopupMenu::new()
                        .item(PopupItem::new("toggle", super::words(s, "timeline.onion")).checked(onion.on))
                        .separator()
                        .submenu(super::words(s, "onionFrameField.before"), before)
                        .submenu(super::words(s, "onionFrameField.after"), after);
                    tx.popup_menu(menu, "onion-more", move |s: &mut State, picked, _tx| {
                        let Some(picked) = picked else { return };
                        if picked == "toggle" {
                            return s.run(CommandId::ToggleOnion);
                        }
                        let n = picked[1..].parse::<u32>().unwrap_or(1);
                        let (before, after) = if picked.starts_with('b') { (n, onion.after) } else { (onion.before, n) };
                        edit(s, Edit::Onion { before, after });
                    });
                })
                .child(ic("chevron-down", 12.0, c(p.text_3))),
        );
    let audio = s.timeline_ui.audio;
    let audible = model.audible;
    let audio_button = toggle("audio", "music", audio, p)
        .on_press(|s: &mut State| s.timeline_ui.audio = !s.timeline_ui.audio)
        .children(audible.then(|| el().absolute(19.0, 5.0).size(6.0, 6.0).radius(3.0).fill(c(p.success_dot)).border(1.5, c(p.surface))));
    let more = button("timeline-more", "more", p).on_press_tx(|s: &mut State, tx: &mut Tx| {
        let menu = PopupMenu::new()
            .item(PopupItem::new("last", super::words(s, "timeline.lastFrame")))
            .item(PopupItem::new("previous-key", super::words(s, "commands.previousKeyframe")))
            .item(PopupItem::new("next-key", super::words(s, "commands.nextKeyframe")))
            .separator()
            .item(PopupItem::new("fit", super::words(s, "timeline.fit")));
        tx.popup_menu(menu, "timeline-more", |s: &mut State, picked, _tx| match picked {
            Some("last") => s.timeline(CommandId::LastFrame, Payload::GlobalNavigation),
            Some("previous-key") => s.timeline(CommandId::PreviousKeyframe, Payload::None),
            Some("next-key") => s.timeline(CommandId::NextKeyframe, Payload::None),
            Some("fit") => s.send(Command::Timeline(Event::Fit)),
            _ => {}
        });
    });
    let end = row()
        .grow(1.0)
        .justify_end()
        .gap(4.0)
        .items_center()
        .child(tools)
        .child(el().size(1.0, 20.0).fill(c(p.line_1)))
        .children(advanced.then_some(auto))
        .child(onion_split)
        .child(audio_button)
        .child(more);


    row().w_full().h_full().px(8.0).gap(12.0).items_center().child(start).child(transport).child(end)
}

use rune::TextEdit;
