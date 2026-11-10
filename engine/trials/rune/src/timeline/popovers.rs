//! The timeline's popovers, each with its contents in one function so a swap to the core's overlay host is one hunk:
//! the keyframe easing editor (`keyframe-easing-popover.mjs`, `keyframe-easing-view.mjs`), the onion skin settings
//! window (`onion-controls.mjs`, `onion-frame-field.mjs`, `features/onion.css`) and the audio options.
//!
//! What they change is the core's (an easing, the onion settings, the scrub sound); which one is open, where, and the
//! Bezier points being dragged before Apply are the hand's.

use super::{edit, words};
use crate::State;
use crate::ui::{BODY, LABEL, SMALL, c, ic};
use rune::shape::{LineCap, Shape};
use rune::{Align, Color, Drag, El, Phase as DragPhase, Side, Tx, canvas, col, el, row, text};
use trial_shell::core::timeline::easing::{Easing, Mode};
use trial_shell::core::timeline::{Edit, Onion, audio::Edit as A};
use trial_shell::look::Palette;

/// The easing popover while it is open: where it points and the easing being chosen.
#[derive(Clone, Debug)]
pub struct EasingOpen {
    pub at: [f32; 2],
    pub easing: Easing,
    pub handle: Option<usize>,
}

fn surface(key: &str, width: f32, p: &Palette) -> El {
    col().key(key.to_string()).w(width).padding(6.0).gap(2.0).radius(14.0).fill(c(p.surface_raised)).border(1.0, c(p.line_2)).shadow(8.0, 24.0, Color { a: 0.3, ..Color::BLACK })
}

fn switch(key: String, on: bool, p: &Palette) -> El {
    el().key(key).size(30.0, 18.0).radius(9.0).fill(if on { c(p.accent) } else { c(p.slider_track) })
        .child(el().absolute(if on { 14.0 } else { 2.0 }, 2.0).size(14.0, 14.0).radius(7.0).fill(if on { c(p.switch_knob_on) } else { c(p.switch_knob_off) }))
}

fn switch_row(key: &str, words: String, on: bool, p: &Palette, flip: impl Fn(&mut State) + 'static) -> El {
    row().key(format!("{key}-row")).w_full().h(32.0).px(10.0).gap(8.0).items_center().radius(8.0).hover(c(p.surface_hover))
        .child(text(words).font(BODY).color(c(p.text_1)).grow(1.0))
        .child(switch(key.to_string(), on, p))
        .on_press(flip)
}

/// A popover's title row: its glyph and name (`eyebrow`: today's small muted group name, as the easing popover's),
/// what sits before the close button (the onion window's switch), then the close button.
fn head(title: String, glyph: Option<&str>, eyebrow: bool, extra: Option<El>, p: &Palette, close: impl Fn(&mut State) + 'static) -> El {
    let mut one = row().w_full().h(30.0).pl(10.0).pr(2.0).gap(8.0).items_center();
    if let Some(glyph) = glyph {
        one = one.child(ic(glyph, 16.0, c(p.text_2)));
    }
    let name = if eyebrow { text(title).font(rune::TextStyle::new(10.5, 600.0)).color(c(p.text_3)) } else { text(title).font(LABEL).color(c(p.text_1)) };
    one.child(name.grow(1.0))
        .children(extra)
        .child(el().key("popover-close").size(26.0, 26.0).radius(6.0).center().hover(c(p.surface_hover)).child(ic("close", 14.0, c(p.text_2))).on_press(close))
}

// ---- Keyframe easing ----

/// The curve well: its 280 × 160 box, as today's SVG (`viewBox 0 0 280 160`), scaled to the popover's width.
const CURVE: [f32; 2] = [244.0, 124.0];
fn to_well([t, v]: [f64; 2]) -> [f32; 2] {
    let (sx, sy) = (CURVE[0] / 280.0, CURVE[1] / 160.0);
    [(30.0 + t as f32 * 230.0) * sx, (140.0 - v as f32 * 130.0) * sy]
}
fn from_well([x, y]: [f32; 2]) -> [f64; 2] {
    let (sx, sy) = (CURVE[0] / 280.0, CURVE[1] / 160.0);
    let t = f64::from(((x / sx) - 30.0) / 230.0).clamp(0.0, 1.0);
    let v = f64::from((140.0 - y / sy) / 130.0).clamp(0.0, 1.0);
    [(t * 1000.0).round() / 1000.0, (v * 1000.0).round() / 1000.0]
}

fn curve(easing: &Easing, p: &Palette) -> Shape {
    let mut shape = Shape::new();
    // Redrawn on every move while a handle is dragged: analytic segments, never a stroked path (tessellated each frame).
    shape = shape
        .line(to_well([0.0, 1.0]), to_well([0.0, 0.0]), 1.0, LineCap::Butt, c(p.line_2))
        .line(to_well([0.0, 0.0]), to_well([1.0, 0.0]), 1.0, LineCap::Butt, c(p.line_2));
    let points = easing.curve(100);
    for pair in points.windows(2) {
        shape = shape.line(to_well(pair[0]), to_well(pair[1]), 3.0, LineCap::Round, c(p.accent));
    }
    if easing.mode == Mode::Bezier {
        let [x1, y1, x2, y2] = easing.bezier;
        let (a, b) = (to_well([x1, y1]), to_well([x2, y2]));
        shape = shape
            .line(to_well([0.0, 0.0]), a, 1.0, LineCap::Butt, c(p.text_3))
            .line(to_well([1.0, 1.0]), b, 1.0, LineCap::Butt, c(p.text_3));
    }
    shape
}

/// The easing popover, at the point it was opened from.
pub fn easing(s: &State, open: &EasingOpen, window: [f32; 2], p: &Palette) -> El {
    let chosen = open.easing;
    let close = |s: &mut State| s.timeline_ui.easing = None;
    let mut card = surface("easing-popover", 256.0, p).child(head(words(s, "keyframeEasingPopover.easing"), None, true, None, p, close));
    for mode in Mode::ALL {
        let checked = chosen.mode == mode && s.timeline_ui.easing.as_ref().is_some_and(|open| open.handle.is_some() || true);
        let mut one = row().key(format!("easing-{}", mode.id())).w_full().h(32.0).px(10.0).gap(8.0).items_center().radius(8.0).hover(c(p.surface_hover))
            .child(text(words(s, mode.label())).font(if checked { LABEL } else { BODY }).color(c(p.text_1)).grow(1.0));
        if checked {
            one = one.child(ic("check", 14.0, c(p.accent)));
        }
        card = card.child(one.on_press(move |s: &mut State| {
            if mode == Mode::Bezier {
                if let Some(open) = s.timeline_ui.easing.as_mut() {
                    open.easing.mode = Mode::Bezier;
                }
                return;
            }
            // Any mode but Bezier applies at once and closes, as today's.
            s.timeline_ui.easing = None;
            edit(s, Edit::Easing(Easing::mode(mode)));
        }));
    }
    if chosen.mode == Mode::Bezier {
        let [x1, y1, x2, y2] = chosen.bezier;
        let handle = |at: usize, point: [f32; 2]| el().key(format!("easing-handle-{at}")).absolute(point[0] - 7.0, point[1] - 7.0).size(14.0, 14.0).radius(7.0).fill(c(p.surface)).border(2.0, c(p.text_3));
        let well = el().key("easing-curve").instant_changes().size(CURVE[0], CURVE[1]).mt(8.0).radius(10.0).fill(c(p.surface_sunken))
            .child(canvas(curve(&chosen, p)).absolute(0.0, 0.0).size(CURVE[0], CURVE[1]))
            .child(handle(0, to_well([x1, y1])))
            .child(handle(1, to_well([x2, y2])))
            .on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                let Some(open) = s.timeline_ui.easing.as_mut() else { return };
                let [x1, y1, x2, y2] = open.easing.bezier;
                if drag.phase == DragPhase::Down {
                    let near = |point: [f32; 2]| (point[0] - drag.start_x).hypot(point[1] - drag.start_y);
                    let (a, b) = (near(to_well([x1, y1])), near(to_well([x2, y2])));
                    open.handle = (a.min(b) < 18.0).then_some(usize::from(b < a));
                }
                if let Some(at) = open.handle {
                    let [t, v] = from_well([drag.x, drag.y]);
                    open.easing.bezier[at * 2] = t;
                    open.easing.bezier[at * 2 + 1] = v;
                }
                if drag.phase == DragPhase::Up {
                    open.handle = None;
                }
            });
        let points = row().gap(4.0).mt(8.0).children(["keyframeEasingView.x", "keyframeEasingView.y", "keyframeEasingView.x2", "keyframeEasingView.y2"].iter().enumerate().map(|(at, key)| {
            col().grow(1.0).gap(3.0)
                .child(text(words(s, key)).font(SMALL).color(c(p.text_3)))
                .child(el().h(26.0).px(6.0).radius(6.0).fill(c(p.surface_sunken)).items_center().child(text(format!("{}", chosen.bezier[at])).font(SMALL.features("'tnum' 1")).color(c(p.text_1))))
        }));
        let apply = el().key("easing-apply").w_full().h(32.0).mt(8.0).radius(16.0).center().fill(c(p.primary)).hover(c(p.primary_hover))
            .child(text(words(s, "common.apply")).font(LABEL).color(c(p.on_primary)))
            .on_press(|s: &mut State| {
                if let Some(open) = s.timeline_ui.easing.take() {
                    edit(s, Edit::Easing(open.easing));
                }
            });
        card = card.child(well).child(points).child(apply);
    }
    let height = if chosen.mode == Mode::Bezier { 30.0 + 6.0 * 32.0 + 8.0 + CURVE[1] + 8.0 + 46.0 + 40.0 + 14.0 } else { 30.0 + 6.0 * 32.0 + 14.0 };
    let x = (open.at[0] - 128.0).clamp(8.0, (window[0] - 264.0).max(8.0));
    let y = (open.at[1] - height - 10.0).clamp(8.0, (window[1] - height - 8.0).max(8.0));
    card.absolute(x, y).modal(true, close)
}

// ---- Onion skin settings ----

fn stepper(s: &State, key: &str, label: &'static str, value: u32, color: [u8; 3], p: &Palette, set: impl Fn(&mut Onion, u32) + Clone + 'static) -> El {
    let step = |glyph: &'static str, by: i64, enabled: bool| {
        let set = set.clone();
        el().key(format!("{key}-{glyph}")).size(28.0, 28.0).radius(6.0).center().hover(c(p.surface_hover)).opacity(if enabled { 1.0 } else { 0.4 }).child(ic(glyph, 13.0, c(p.text_2)))
            .on_press(move |s: &mut State| {
                if !enabled {
                    return;
                }
                let mut onion = s.session.core().timeline().model().onion;
                set(&mut onion, (i64::from(value) + by).clamp(0, 99) as u32);
                edit(s, Edit::OnionSettings(onion));
            })
    };
    row().key(key.to_string()).w_full().h(36.0).px(10.0).gap(8.0).items_center()
        .child(el().size(14.0, 14.0).radius(7.0).fill(crate::ui::rgb(color)))
        .child(text(words(s, label)).font(BODY).color(c(p.text_2)).grow(1.0))
        .child(
            row().h(30.0).radius(8.0).fill(c(p.surface_sunken)).items_center()
                .child(step("minus", -1, value > 0))
                .child(el().w(34.0).center().child(text(value.to_string()).font(LABEL.features("'tnum' 1")).color(c(p.text_1))))
                .child(step("plus", 1, value < 99)),
        )
}

/// The onion skin settings window, over the onion button's menu arrow.
pub fn onion(s: &State, p: &Palette) -> El {
    let onion = s.session.core().timeline().model().onion;
    let close = |s: &mut State| s.timeline_ui.onion_open = false;
    let set = |change: fn(&mut Onion)| move |s: &mut State| {
        let mut onion = s.session.core().timeline().model().onion;
        change(&mut onion);
        edit(s, Edit::OnionSettings(onion));
    };
    let power = switch("onion-power".into(), onion.on, p).mr(4.0).on_press(|s: &mut State| s.run(trial_shell::core::commands::CommandId::ToggleOnion));
    let title = head(words(s, "onionControls.onionSkin"), Some("onion"), false, Some(power), p, close);
    // Opacity: a slider the hand drags, and its percentage.
    const W: f32 = 140.0;
    let at = f32::from(onion.opacity) / 100.0 * W;
    let opacity = row().key("onion-opacity").w_full().h(36.0).px(10.0).gap(10.0).items_center()
        .child(text(words(s, "onionControls.opacity")).font(BODY).color(c(p.text_2)).w(64.0))
        .child(
            el().key("onion-opacity-slider").instant_changes().size(W, 20.0)
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                    let mut onion = s.session.core().timeline().model().onion;
                    onion.opacity = ((drag.x / W).clamp(0.0, 1.0) * 100.0).round() as u8;
                    edit(s, Edit::OnionSettings(onion));
                })
                .child(el().absolute(0.0, 8.0).size(W, 4.0).radius(2.0).fill(c(p.slider_track)))
                .child(el().absolute(0.0, 8.0).size(at, 4.0).radius(2.0).fill(c(p.slider_fill)))
                .child(el().absolute((at - 7.0).clamp(0.0, W - 14.0), 3.0).size(14.0, 14.0).radius(7.0).fill(c(p.slider_thumb)).border(1.0, c(p.line_2))),
        )
        .child(el().grow(1.0))
        .child(row().h(26.0).px(6.0).radius(6.0).fill(c(p.surface_sunken)).items_center().child(text(format!("{}", onion.opacity)).font(SMALL.features("'tnum' 1")).color(c(p.text_1))).child(text("%").font(SMALL).color(c(p.text_3))));
    let scope = crate::ui::segmented("onion-scope", &[words(s, "onionControls.allFigures"), words(s, "onionControls.selected")], usize::from(onion.selected_only), 128.0, 28.0, None, p, |s, index| {
        let mut onion = s.session.core().timeline().model().onion;
        onion.selected_only = index == 1;
        edit(s, Edit::OnionSettings(onion));
    });
    let sample = crate::ui::segmented("onion-sample", &[words(s, "onionControls.poses"), words(s, "onionControls.everyFrame")], usize::from(onion.every_frame), 100.0, 26.0, None, p, |s, index| {
        let mut onion = s.session.core().timeline().model().onion;
        onion.every_frame = index == 1;
        edit(s, Edit::OnionSettings(onion));
    });
    let more = s.timeline_ui.onion_more;
    let mut card = surface("onion-popover", 288.0, p)
        .child(title)
        .child(col().w_full().gap(0.0).opacity(if onion.on { 1.0 } else { 0.6 })
            .child(stepper(s, "onion-before", "onionFrameField.before", onion.before, onion.before_color, p, |o: &mut Onion, v| o.before = v))
            .child(stepper(s, "onion-after", "onionFrameField.after", onion.after, onion.after_color, p, |o: &mut Onion, v| o.after = v))
            .child(opacity)
            .child(row().w_full().px(10.0).py(4.0).child(scope))
            .child(switch_row("onion-tint", words(s, "onionControls.tint"), onion.tint, p, set(|o| o.tint = !o.tint)))
            .child(switch_row("onion-fade", words(s, "onionControls.fade"), onion.fade, p, set(|o| o.fade = !o.fade)))
            .child(switch_row("onion-markers", words(s, "onionControls.timelineMarkers"), onion.markers, p, set(|o| o.markers = !o.markers))))
        .child(el().w_full().h(1.0).mt(4.0).fill(c(p.line_1)))
        .child(row().key("onion-more").w_full().h(32.0).px(10.0).gap(6.0).items_center().radius(8.0).hover(c(p.surface_hover))
            .child(ic(if more { "chevron-down" } else { "chevron-right" }, 12.0, c(p.text_3)))
            .child(text(words(s, "onionControls.more")).font(BODY).color(c(p.text_2)))
            .on_press(|s: &mut State| s.timeline_ui.onion_more = !s.timeline_ui.onion_more));
    if more {
        let every = onion.step;
        card = card
            .child(row().w_full().h(36.0).px(10.0).gap(8.0).items_center().child(text(words(s, "onionControls.sample")).font(BODY).color(c(p.text_2)).grow(1.0)).child(sample))
            .child(row().w_full().h(36.0).px(10.0).gap(8.0).items_center()
                .child(text(words(s, "onionControls.every")).font(BODY).color(c(p.text_2)).grow(1.0))
                .child(row().h(30.0).radius(8.0).fill(c(p.surface_sunken)).items_center()
                    .child(el().key("onion-step-less").size(28.0, 28.0).radius(6.0).center().hover(c(p.surface_hover)).child(ic("minus", 13.0, c(p.text_2))).on_press(move |s: &mut State| {
                        let mut onion = s.session.core().timeline().model().onion;
                        onion.step = every.saturating_sub(1).max(1);
                        edit(s, Edit::OnionSettings(onion));
                    }))
                    .child(el().w(34.0).center().child(text(every.to_string()).font(LABEL.features("'tnum' 1")).color(c(p.text_1))))
                    .child(el().key("onion-step-more").size(28.0, 28.0).radius(6.0).center().hover(c(p.surface_hover)).child(ic("plus", 13.0, c(p.text_2))).on_press(move |s: &mut State| {
                        let mut onion = s.session.core().timeline().model().onion;
                        onion.step = (every + 1).min(20);
                        edit(s, Edit::OnionSettings(onion));
                    }))))
            .child(switch_row("onion-on-top", words(s, "onionControls.showOnTop"), onion.on_top, p, set(|o| o.on_top = !o.on_top)))
            .child(switch_row("onion-joined", words(s, "onionControls.joinedFigures"), onion.joined, p, set(|o| o.joined = !o.joined)))
            .child(switch_row("onion-camera", words(s, "onionControls.cameraOutline"), onion.camera, p, set(|o| o.camera = !o.camera)));
    }
    card.anchored("onion-more", Side::Top, Align::End, 8.0).modal(true, close)
}

// ---- Audio options ----

pub fn audio_options(s: &State, p: &Palette) -> El {
    let on = s.session.core().timeline().model().audio.scrub_sound;
    let close = |s: &mut State| s.timeline_ui.audio_options = false;
    surface("audio-options-popover", 300.0, p)
        .child(head(words(s, "audioTimeline.audioOptions"), Some("settings"), false, None, p, close))
        .child(
            row().key("audio-scrub-row").w_full().px(10.0).py(6.0).gap(10.0).items_center().radius(8.0).hover(c(p.surface_hover))
                .child(col().grow(1.0).gap(2.0)
                    .child(text(words(s, "audioTimeline.hearAudioWhileScrubbing")).font(BODY).color(c(p.text_1)))
                    .child(text(words(s, "audioTimeline.playShortSnippetsAsYouDragThePlayhead")).font(SMALL).color(c(p.text_3)).wrap()))
                .child(switch("audio-scrub".into(), on, p))
                .on_press(move |s: &mut State| edit(s, Edit::Audio(A::ScrubSound(!on)))),
        )
        .anchored("audio-options", Side::Top, Align::End, 6.0)
        .modal(true, close)
}
