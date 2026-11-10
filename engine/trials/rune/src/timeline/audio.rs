//! The sound under the sheet (`audio-timeline.mjs`, `legacy/41-audio.css`): the lane's bar (Audio, Import audio, Add
//! track, Fit animation, the chosen clip's volume, Split, Duplicate and Delete, Options, Close), then a row per track
//! (its name, M and S, its volume) with its clips and their waveforms, the drop row under them, or the empty invitation.
//!
//! Everything here is the core's lane (`core.timeline().model().audio`); a clip being dragged and a volume being scrubbed
//! are the hand's until they land, as one session command each.

use super::{Gesture, edit, words};
use crate::State;
use crate::ui::{LABEL, SMALL, c, ic};
use rune::shape::Shape;
use crate::shell::popup::{OpenMenu, PopupItem, PopupMenu};
use rune::{Color, Drag, El, Phase as DragPhase, Tx, canvas, el, memo, row, text};
use trial_shell::core::timeline::audio::{self as lane, DROP, Edit as A, ROW, TOOLBAR};
use trial_shell::core::timeline::{Edit, Model};
use trial_shell::look::Palette;

fn send(s: &mut State, change: A) {
    edit(s, Edit::Audio(change));
}

fn with_alpha(color: Color, a: f32) -> Color {
    Color { a: color.a * a, ..color }
}

/// The lane's height under the rows, at most a little over half the sheet.
pub fn height(model: &Model, sheet: f32) -> f32 {
    if !model.audio.open {
        return 0.0;
    }
    (model.audio.height() as f32).min((sheet * 0.58).max(TOOLBAR as f32 + 40.0)).min(sheet)
}

fn bar_button(key: &str, glyph: &str, words: Option<String>, p: &Palette) -> El {
    let mut one = row().key(key.to_string()).h(26.0).px(7.0).gap(5.0).radius(7.0).items_center().hover(c(p.surface_hover)).child(ic(glyph, 14.0, c(p.text_2)));
    if let Some(words) = words {
        one = one.child(text(words).font(SMALL).color(c(p.text_2)));
    }
    one
}

/// A volume as a short track the hand scrubs (0 to 400 %), and its percentage.
fn volume(key: String, gain: f64, p: &Palette, on_drag: impl Fn(&mut State, f64, bool) + 'static) -> El {
    const W: f32 = 56.0;
    let at = (gain / 4.0).clamp(0.0, 1.0) as f32 * W;
    row().gap(6.0).items_center()
        .child(
            el().key(key).instant_changes().size(W, 18.0)
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                    let value = f64::from((drag.x / W).clamp(0.0, 1.0)) * 4.0;
                    let value = (value * 100.0).round() / 100.0;
                    on_drag(s, value, drag.phase == DragPhase::Up);
                })
                .child(el().absolute(0.0, 7.5).size(W, 3.0).radius(1.5).fill(c(p.slider_track)))
                .child(el().absolute(0.0, 7.5).size(at, 3.0).radius(1.5).fill(c(p.audio_ink)))
                .child(el().absolute((at - 5.0).clamp(0.0, W - 10.0), 4.0).size(10.0, 10.0).radius(5.0).fill(c(p.slider_thumb)).border(1.0, c(p.line_2))),
        )
        .child(text(format!("{}%", (gain * 100.0).round() as i64)).font(SMALL.features("'tnum' 1")).color(c(p.text_3)).w(36.0))
}

/// The lane's bar.
fn toolbar(s: &State, width: f32, p: &Palette) -> El {
    let model = s.session.core().timeline().model();
    let audio = &model.audio;
    let title = if audio.tracks.is_empty() { words(s, "audioTimeline.audio2") } else { crate::ui::msg(s, &trial_shell::core::i18n::Msg::new("audioTimeline.audioLength").with("length", audio.tracks.len() as f64)) };
    let fps = model.fps.max(1.0);
    let mut bar = row().key("audio-toolbar").size(width, TOOLBAR as f32).px(10.0).gap(6.0).items_center().fill(c(p.sheet_surface))
        .border_sides([1.0, 0.0, 1.0, 0.0], c(p.sheet_line))
        .child(ic("music", 14.0, c(p.audio_ink)))
        .child(text(title).font(LABEL).color(c(p.text_1)).mr(6.0))
        .child(
            row().key("audio-import").h(26.0).px(8.0).gap(5.0).radius(7.0).items_center().fill(c(p.audio_fill)).hover(with_alpha(c(p.audio_ink), 0.18))
                .child(ic("plus", 13.0, c(p.audio_ink)))
                .child(text(words(s, "audioTimeline.importAudio")).font(rune::TextStyle::new(11.0, 600.0)).color(c(p.audio_ink)))
                .on_press(|s: &mut State| {
                    let track = s.session.core().timeline().model().audio.track.clone();
                    send(s, A::Import { path: None, track, start: None });
                }),
        )
        .child(bar_button("audio-add-track", "plus", Some(words(s, "audioTimeline.addTrack")), p).on_press(|s: &mut State| send(s, A::AddTrack)));
    if audio.end > f64::from(model.total) / fps + 1e-9 {
        bar = bar.child(bar_button("audio-fit", "chevron-right", Some(words(s, "audioTimeline.fitAnimation")), p).on_press(|s: &mut State| send(s, A::Fit)));
    }
    if audio.importing {
        bar = bar.child(text(words(s, "audioTimeline.importAudio2")).font(SMALL).color(c(p.text_3)));
    }
    bar = bar.child(el().grow(1.0));
    // The chosen clip's own controls (today's Clip popover, laid in the bar).
    if let Some((_, clip)) = audio.clip.as_deref().and_then(|id| audio.clip(id)) {
        let id = clip.id.clone();
        let shown = match &s.timeline_ui.gesture {
            Gesture::ClipGain { id: held, gain } if *held == clip.id => *gain,
            _ => clip.gain,
        };
        let (a, b, d) = (id.clone(), id.clone(), id.clone());
        let time = model.tick / fps;
        let inside = time > clip.start && time < clip.start + clip.duration;
        bar = bar
            .child(text(clip.name.clone()).font(SMALL).color(c(p.text_2)).truncate().max_w(140.0))
            .child(text(words(s, "audioTimeline.volume")).font(SMALL).color(c(p.text_3)))
            .child(volume("audio-clip-volume".into(), shown, p, move |s, gain, done| {
                if done {
                    s.timeline_ui.gesture = Gesture::None;
                    send(s, A::Gain { id: id.clone(), gain });
                } else {
                    s.timeline_ui.gesture = Gesture::ClipGain { id: id.clone(), gain };
                }
            }))
            .child(bar_button("audio-split", "cut", Some(words(s, "audioTimeline.split")), p).opacity(if inside { 1.0 } else { 0.4 }).on_press(move |s: &mut State| if inside { send(s, A::Split { id: a.clone() }) }))
            .child(bar_button("audio-duplicate", "duplicate", None, p).on_press(move |s: &mut State| send(s, A::Duplicate { id: b.clone() })))
            .child(bar_button("audio-delete", "trash", None, p).on_press(move |s: &mut State| send(s, A::Delete { id: d.clone() })));
    }
    bar.child(bar_button("audio-options", "settings", Some(words(s, "audioTimeline.options")), p).on_press(|s: &mut State| s.timeline_ui.audio_options = !s.timeline_ui.audio_options))
        .child(bar_button("audio-close", "close", None, p).on_press(|s: &mut State| send(s, A::Open(false))))
}

/// A clip's waveform: a bar per column, mirrored about the middle, in the lane's ink. Each bar is one analytic butt
/// segment (one instance, no triangles), never a filled polygon, which Rune would tessellate on every frame the lane is
/// drawn (docs/native/performance.md). The bars do not overlap, so the translucent ink is not darker anywhere.
fn waveform(bars: &lane::Bars, width: f32, height: f32, ink: Color) -> Shape {
    let mut shape = Shape::new();
    let count = bars.peaks.len().max(1);
    let step = width / count as f32;
    let middle = height / 2.0;
    let wide = (step - 1.0).max(0.6);
    for (at, peak) in bars.peaks.iter().enumerate() {
        let h = (peak * (height - 4.0)).max(1.0);
        let x = at as f32 * step + wide / 2.0;
        shape = shape.line([x, middle - h / 2.0], [x, middle + h / 2.0], wide, rune::shape::LineCap::Butt, ink);
    }
    shape
}

fn clip_menu(s: &mut State, id: String, press: rune::PointerPress, tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("split", words(s, "audioTimeline.splitAtPlayhead")))
        .item(PopupItem::new("duplicate", words(s, "audioTimeline.duplicateAudioClip")))
        .separator()
        .item(PopupItem::new("delete", words(s, "audioTimeline.deleteAudioClip")));
    tx.open_menu(menu, press, move |s: &mut State, picked, _tx| match picked {
        Some("split") => send(s, A::Split { id: id.clone() }),
        Some("duplicate") => send(s, A::Duplicate { id: id.clone() }),
        Some("delete") => send(s, A::Delete { id: id.clone() }),
        _ => {}
    });
}

fn track_menu(s: &mut State, id: String, press: rune::PointerPress, tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("import", words(s, "audioTimeline.importAudioHere")))
        .separator()
        .item(PopupItem::new("delete", words(s, "audioTimeline.deleteAudioTrack")));
    tx.open_menu(menu, press, move |s: &mut State, picked, _tx| match picked {
        Some("import") => send(s, A::Import { path: None, track: Some(id.clone()), start: None }),
        Some("delete") => send(s, A::DeleteTrack { id: id.clone() }),
        _ => {}
    });
}

/// The lane at `top` of the sheet's body, `height` tall: its bar, then the tracks moved by the sheet's scroll.
pub fn view(s: &State, names: f32, width: f32, top: f32, height: f32, p: &Palette) -> El {
    let model = s.session.core().timeline().model();
    let audio = &model.audio;
    let g = &model.geometry;
    let per_second = (g.tick_width * model.fps.max(1.0)) as f32;
    let sx = g.scroll_x as f32;
    let body_h = (height - TOOLBAR as f32).max(0.0);
    let mut lanes = el().key("audio-body").absolute(0.0, TOOLBAR as f32).size(width, body_h).clip_rounded(0.0).fill(c(p.sheet_surface));
    if audio.tracks.is_empty() {
        lanes = lanes.child(
            row().absolute(0.0, 0.0).size(width, body_h).center().gap(14.0)
                .child(el().size(40.0, 40.0).radius(20.0).center().fill(c(p.audio_fill)).child(ic("music", 18.0, c(p.audio_ink))))
                .child(
                    rune::col().gap(6.0).max_w(420.0)
                        .child(text(words(s, "audioTimeline.addMusicDialogueOrSoundEffects")).font(LABEL).color(c(p.text_1)))
                        .child(text(words(s, "audioTimeline.dropAnAudioFileHereOrImportOne")).font(SMALL).color(c(p.text_3)).wrap())
                        .child(
                            row().gap(6.0)
                                .child(row().key("audio-empty-import").h(26.0).px(10.0).radius(13.0).items_center().fill(c(p.primary)).child(text(words(s, "audioTimeline.importAudio2")).font(rune::TextStyle::new(11.0, 600.0)).color(c(p.on_primary))).on_press(|s: &mut State| send(s, A::Import { path: None, track: None, start: None })))
                                .child(row().key("audio-empty-track").h(26.0).px(10.0).radius(13.0).items_center().fill(c(p.control_soft)).hover(c(p.control_soft_hover)).child(text(words(s, "audioTimeline.addEmptyTrack")).font(rune::TextStyle::new(11.0, 600.0)).color(c(p.text_1))).on_press(|s: &mut State| send(s, A::AddTrack))),
                        ),
                ),
        );
        return el().key("audio-lane").absolute(0.0, top).size(width, height).child(toolbar(s, width, p)).child(lanes);
    }
    let dragging = match &s.timeline_ui.gesture {
        Gesture::Clip { id, start, row } => Some((id.clone(), *start, *row)),
        _ => None,
    };
    let lane_w = (width - names).max(0.0);
    for (index, track) in audio.tracks.iter().enumerate() {
        let y = index as f32 * ROW as f32;
        let chosen = audio.track.as_deref() == Some(track.id.as_str());
        let target = dragging.as_ref().is_some_and(|(_, _, row)| *row == Some(index));
        // The track's label: its name, mute and solo, its volume and its menu.
        let (id_m, id_s, id_v, id_menu, id_press) = (track.id.clone(), track.id.clone(), track.id.clone(), track.id.clone(), track.id.clone());
        let (mute, solo) = (track.mute, track.solo);
        let shown_gain = match &s.timeline_ui.gesture {
            Gesture::TrackGain { id, gain } if *id == track.id => *gain,
            _ => track.gain,
        };
        let toggle = |key: String, letter: &str, on: bool| el().key(key).size(22.0, 22.0).radius(5.0).center().fill(if on { c(p.audio_fill) } else { Color::TRANSPARENT }).hover(c(p.surface_hover)).child(text(letter.to_string()).font(rune::TextStyle::new(10.5, 700.0)).color(if on { c(p.audio_ink) } else { c(p.text_3) }));
        let label = rune::col().key(format!("audio-label-{}", track.id)).absolute(0.0, y).size(names, ROW as f32).px(10.0).py(8.0).gap(6.0)
            .fill(if chosen || target { c(p.sheet_selected) } else { c(p.sheet_surface) })
            .border_sides([0.0, 0.0, 1.0, 0.0], c(p.sheet_lane))
            .on_press(move |s: &mut State| send(s, A::Select { clip: None, track: Some(id_press.clone()) }))
            .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| track_menu(s, id_menu.clone(), press, tx))
            .child(
                row().gap(4.0).items_center()
                    .child(text(track.name.clone()).font(rune::TextStyle::new(12.0, 600.0)).color(if track.mute { c(p.text_3) } else { c(p.text_1) }).truncate().grow(1.0))
                    .child(toggle(format!("audio-mute-{}", track.id), &words(s, "audioTimeline.m"), mute).on_press(move |s: &mut State| send(s, A::Track { id: id_m.clone(), name: None, gain: None, mute: Some(!mute), solo: None })))
                    .child(toggle(format!("audio-solo-{}", track.id), &words(s, "audioTimeline.s"), solo).on_press(move |s: &mut State| send(s, A::Track { id: id_s.clone(), name: None, gain: None, mute: None, solo: Some(!solo) }))),
            )
            .child(volume(format!("audio-volume-{}", track.id), shown_gain, p, move |s, gain, done| {
                if done {
                    s.timeline_ui.gesture = Gesture::None;
                    send(s, A::Track { id: id_v.clone(), name: None, gain: Some(gain), mute: None, solo: None });
                } else {
                    s.timeline_ui.gesture = Gesture::TrackGain { id: id_v.clone(), gain };
                }
            }));
        lanes = lanes.child(label);
        // The track's clips, moved by the sheet's scroll.
        let mut row_el = el().key(format!("audio-row-{}", track.id)).absolute(names, y).size(lane_w, ROW as f32).clip_rounded(0.0)
            .fill(if target { with_alpha(c(p.audio_fill), 0.6) } else { Color::TRANSPARENT })
            .child(el().absolute(0.0, ROW as f32 - 1.0).size(lane_w, 1.0).fill(c(p.sheet_lane)));
        for clip in &track.clips {
            let moving = dragging.as_ref().filter(|(id, _, _)| *id == clip.id);
            let start = moving.map_or(clip.start, |(_, start, _)| *start);
            let x = start as f32 * per_second - sx;
            let w = (clip.duration as f32 * per_second).max(4.0);
            if x > lane_w || x + w < 0.0 {
                continue;
            }
            let selected = audio.clip.as_deref() == Some(clip.id.as_str());
            let ink = if track.mute { with_alpha(c(p.audio_ink), 0.45) } else { c(p.audio_ink) };
            // Only the part in view is drawn: a long clip zoomed in is not a canvas a mile wide.
            let (from, to) = (x.max(-8.0), (x + w).min(lane_w + 8.0));
            // The bars over the clip's whole width, made once per set of bars and zoom; scrolling only moves them.
            let wave = clip.bars.as_ref().map(|bars| {
                let key = (bars.id, w.to_bits(), track.mute, crate::ui::look_key(s, p));
                let bars = bars.clone();
                let shape = memo(format!("audio-wave-{}", clip.id), key, move || canvas(waveform(&bars, w, 44.0, with_alpha(ink, 0.55))).size(w, 44.0));
                el().absolute(x - from, 0.0).size(w, 44.0).child(shape)
            });
            let id = clip.id.clone();
            let menu_id = clip.id.clone();
            let base = clip.start;
            let block = el().key(format!("audio-clip-{}", clip.id)).absolute(from, 3.0).size((to - from).max(4.0), 58.0).radius(6.0).clip_rounded(6.0)
                .fill(with_alpha(c(p.audio_fill), 0.7))
                .border(if selected { 2.0 } else { 1.0 }, if selected { ink } else { with_alpha(ink, 0.4) })
                .child(el().absolute(0.0, 12.0).size((to - from).max(4.0), 44.0).children(wave))
                .child(text(clip.name.clone()).font(rune::TextStyle::new(10.0, 600.0)).color(ink).truncate().absolute(9.0, 2.0).max_w((to - from - 12.0).max(0.0)))
                .opacity(if moving.is_some() { 0.85 } else { 1.0 })
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                    let model = s.session.core().timeline().model();
                    let per_second = model.geometry.tick_width * model.fps.max(1.0);
                    let tracks = model.audio.tracks.len();
                    match drag.phase {
                        DragPhase::Down => {
                            send(s, A::Select { clip: Some(id.clone()), track: None });
                            s.timeline_ui.gesture = Gesture::Clip { id: id.clone(), start: base, row: Some(index) };
                        }
                        DragPhase::Move => {
                            // Whole frames: a clip lands on a frame's edge, as today's snapping does.
                            let fps = model.fps.max(1.0);
                            let start = (((base + f64::from(drag.dx) / per_second) * fps).round() / fps).max(0.0);
                            let rows = (index as f64 + (f64::from(drag.start_y + 3.0 + drag.dy) / ROW).floor()) as i64;
                            let row = (rows >= 0 && (rows as usize) < tracks).then_some(rows as usize).or(if rows as usize >= tracks { None } else { Some(0) });
                            s.timeline_ui.gesture = Gesture::Clip { id: id.clone(), start, row };
                        }
                        DragPhase::Up => {
                            if let Gesture::Clip { id, start, row } = std::mem::take(&mut s.timeline_ui.gesture) {
                                let moved = (start - base).abs() > 1e-9 || row != Some(index);
                                if moved {
                                    let track = match row {
                                        Some(at) if at != index => model.audio.tracks.get(at).map(|t| t.id.clone()),
                                        Some(_) => None,
                                        None => Some(String::new()),
                                    };
                                    send(s, A::Move { id, start, track });
                                }
                            }
                        }
                    }
                })
                .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
                    send(s, A::Select { clip: Some(menu_id.clone()), track: None });
                    clip_menu(s, menu_id.clone(), press, tx);
                });
            // A clip at rest is drawn from a raster of itself: its waveform is a segment per column (over a thousand for a
            // few seconds), which Rune would otherwise paint on every frame of playback and scrubbing. Dragged, it follows
            // the pointer live.
            row_el = row_el.child(if moving.is_some() { block.instant_changes() } else { block.cache() });
        }
        lanes = lanes.child(row_el);
    }
    // The drop row: a clip dragged here gets a track of its own.
    let drop_y = audio.tracks.len() as f32 * ROW as f32;
    let dropping = dragging.as_ref().is_some_and(|(_, _, row)| row.is_none());
    lanes = lanes.child(
        el().key("audio-new-lane").absolute(names + 6.0, drop_y + 5.0).size((lane_w - 12.0).max(0.0), DROP as f32 - 10.0).radius(6.0).center()
            .border(1.0, if dropping { c(p.audio_ink) } else { c(p.line_2) }).border_dash(4.0, 3.0)
            .fill(if dropping { c(p.audio_fill) } else { Color::TRANSPARENT })
            .on_double_press(|s: &mut State| send(s, A::AddTrack))
            .child(text(words(s, "audioTimeline.dropAClipHereToCreateATrack")).font(SMALL).color(c(p.text_3))),
    );
    lanes = lanes.child(el().absolute(names - 1.0, 0.0).size(1.0, body_h).fill(c(p.sheet_line)));
    el().key("audio-lane").absolute(0.0, top).size(width, height).child(lanes).child(toolbar(s, width, p))
}

/// The lane's bar height.
pub fn toolbar_height() -> f32 {
    TOOLBAR as f32
}
