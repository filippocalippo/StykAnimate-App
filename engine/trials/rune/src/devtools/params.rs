//! Live parameters: the tunable constants of the stage's picture, its gestures and the tools themselves, changed
//! while the application runs. The devtools engine's registry owns each one's type, range, default and current
//! value; its setters hand a change to the interface thread, which applies it on the next turn.

use super::on::words;
use crate::State;
use crate::ui::{LABEL, SMALL, c, ic, msg};
use rune::{Color, El, ScrollSpec, col, el, row, text};
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, Sender, channel};
use styk_devtools_engine::params::{Descriptor, Kind, Registry};
use trial_shell::core::i18n::Msg;
use trial_shell::core::settings::PlaybackQuality;
use trial_shell::core::stage::Gestures;
use trial_shell::look::Palette;

/// A change for the interface thread: the registry's setters run wherever it is changed from.
#[derive(Clone, Debug)]
enum Apply {
    Quality(f64),
    Samples(u8),
    Playback(PlaybackQuality),
    ScrollZooms(bool),
    Smooth(bool),
    Own,
}

pub struct Params {
    registry: Registry,
    applies: Receiver<Apply>,
    /// The tools' own values, read every turn (no lock: the registry is the interface thread's).
    budget_ms: f64,
    freeze_ms: f64,
    refresh_hz: f64,
    capture_mb: i64,
    capture_seconds: f64,
    scroll_zooms: bool,
    smooth: bool,
    pub error: Option<String>,
    /// Counts changes to the values, so the panel is built again only when one changed (`memo`).
    version: u64,
}

fn float(name: &str, min: f64, max: f64, default: f64, unit: &str) -> Descriptor {
    Descriptor { name: name.into(), kind: Kind::Float { min, max }, default: json!(default), unit: unit.into(), restart: false }
}

fn integer(name: &str, min: i64, max: i64, default: i64, unit: &str) -> Descriptor {
    Descriptor { name: name.into(), kind: Kind::Integer { min, max }, default: json!(default), unit: unit.into(), restart: false }
}

fn choice(name: &str, options: &[&str], default: &str) -> Descriptor {
    Descriptor { name: name.into(), kind: Kind::Enum(options.iter().map(|o| o.to_string()).collect()), default: json!(default), unit: String::new(), restart: false }
}

fn switch(name: &str, default: bool) -> Descriptor {
    Descriptor { name: name.into(), kind: Kind::Bool, default: json!(default), unit: String::new(), restart: false }
}

impl Default for Params {
    fn default() -> Params {
        let (send, applies) = channel::<Apply>();
        let mut registry = Registry::default();
        let mut add = |descriptor: Descriptor, apply: fn(&Value) -> Option<Apply>, send: &Sender<Apply>| {
            let send = send.clone();
            let _ = registry.register(descriptor, move |value| {
                let apply = apply(value).ok_or("not a value of this parameter")?;
                send.send(apply).map_err(|e| e.to_string())
            });
        };
        add(float("stage.quality", 0.25, 1.0, 1.0, "×"), |v| v.as_f64().map(Apply::Quality), &send);
        add(choice("stage.samples", &["1", "4"], "4"), |v| v.as_str().and_then(|s| s.parse().ok()).map(Apply::Samples), &send);
        add(
            choice("playback.quality", &["normal", "medium", "low", "draft"], "normal"),
            |v| {
                Some(Apply::Playback(match v.as_str()? {
                    "medium" => PlaybackQuality::Medium,
                    "low" => PlaybackQuality::Low,
                    "draft" => PlaybackQuality::Draft,
                    _ => PlaybackQuality::Normal,
                }))
            },
            &send,
        );
        add(switch("stage.scroll_zooms", false), |v| v.as_bool().map(Apply::ScrollZooms), &send);
        add(switch("stage.smooth_zoom", false), |v| v.as_bool().map(Apply::Smooth), &send);
        add(float("overlay.budget_ms", 4.0, 50.0, 16.7, "ms"), |_| Some(Apply::Own), &send);
        add(float("overlay.freeze_ms", 20.0, 500.0, 50.0, "ms"), |_| Some(Apply::Own), &send);
        add(integer("overlay.refresh_hz", 1, 60, 10, "Hz"), |_| Some(Apply::Own), &send);
        add(integer("capture.cap_mb", 1, 256, 64, "MiB"), |_| Some(Apply::Own), &send);
        add(float("capture.seconds", 1.0, 30.0, 5.0, "s"), |_| Some(Apply::Own), &send);
        Params { registry, applies, budget_ms: 16.7, freeze_ms: 50.0, refresh_hz: 10.0, capture_mb: 64, capture_seconds: 5.0, scroll_zooms: false, smooth: false, error: None, version: 0 }
    }
}

impl Params {
    pub fn budget_ms(&self) -> f64 {
        self.budget_ms
    }
    pub fn freeze_ms(&self) -> f64 {
        self.freeze_ms
    }
    pub fn refresh_hz(&self) -> f64 {
        self.refresh_hz.max(1.0)
    }
    pub fn capture_bytes(&self) -> usize {
        (self.capture_mb.clamp(1, 256) as usize) << 20
    }
    pub fn capture_seconds(&self) -> f64 {
        self.capture_seconds
    }

    fn read_own(&mut self) {
        self.version += 1;
        let f = |r: &Registry, name: &str, or: f64| r.get(name).and_then(Value::as_f64).unwrap_or(or);
        self.budget_ms = f(&self.registry, "overlay.budget_ms", 16.7);
        self.freeze_ms = f(&self.registry, "overlay.freeze_ms", 50.0);
        self.refresh_hz = f(&self.registry, "overlay.refresh_hz", 10.0);
        self.capture_mb = f(&self.registry, "capture.cap_mb", 64.0) as i64;
        self.capture_seconds = f(&self.registry, "capture.seconds", 5.0);
    }

    fn set(&mut self, name: &str, value: Value) {
        self.error = self.registry.set(name, value, false).err();
        self.read_own();
    }
}

/// Applies the changes the registry's setters handed over. True when one was applied.
pub fn poll(s: &mut State) -> bool {
    let applies: Vec<Apply> = s.devtools.params.applies.try_iter().collect();
    if applies.is_empty() {
        return false;
    }
    let stage = s.session.stage();
    for apply in applies {
        let line = format!("{apply:?}");
        match apply {
            Apply::Quality(q) => {
                if let Some(stage) = &stage {
                    stage.tune(Some(q), None);
                }
            }
            Apply::Samples(n) => {
                if let Some(stage) = &stage {
                    stage.tune(None, Some(n));
                }
            }
            Apply::Playback(quality) => {
                if let Some(stage) = &stage {
                    stage.playback_quality(quality);
                }
            }
            Apply::ScrollZooms(on) => s.devtools.params.scroll_zooms = on,
            Apply::Smooth(on) => s.devtools.params.smooth = on,
            Apply::Own => {}
        }
        if matches!(line.as_str(), l if l.starts_with("ScrollZooms") || l.starts_with("Smooth"))
            && let Some(stage) = &stage
        {
            stage.set_gestures(Gestures { scroll_zooms: s.devtools.params.scroll_zooms, smooth: s.devtools.params.smooth, reduced_motion: true });
        }
        let now = s.devtools.now_ms();
        s.devtools.logs.push(super::logs::Level::Info, "parameters", line, now);
    }
    s.devtools.params.version += 1;
    true
}

fn shown(value: &Value, unit: &str) -> String {
    let number = match value {
        Value::Number(n) if n.is_f64() => format!("{:.2}", n.as_f64().unwrap_or_default()).trim_end_matches('0').trim_end_matches('.').to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if unit.is_empty() { number } else { format!("{number} {unit}") }
}

fn step_of(kind: &Kind, name: &str) -> f64 {
    match (kind, name) {
        (_, "overlay.budget_ms") => 0.5,
        (_, "overlay.freeze_ms") => 5.0,
        (_, "stage.quality") => 0.05,
        (Kind::Float { min, max }, _) => ((max - min) / 20.0).max(0.01),
        _ => 1.0,
    }
}

pub fn view(s: &State, body: El, p: &Palette) -> El {
    let version = (s.devtools.params.version, s.devtools.params.error.as_deref(), crate::ui::look_key(s, p));
    body.child(rune::memo::memo("dev-params-list", version, || list(s, p)))
}

fn list(s: &State, p: &Palette) -> El {
    let params = &s.devtools.params;
    let rows = params.registry.page(0);
    let mut list = col().w_full().gap(14.0).padding(12.0);
    if rows.is_empty() {
        list = list.child(text(words(s, "dev.params.empty")).font(SMALL).color(c(p.text_3)));
    }
    for row_data in rows {
        let d = row_data.descriptor.clone();
        let name = d.name.clone();
        let value = row_data.pending.clone().unwrap_or_else(|| row_data.effective.clone());
        let mut control = row().gap(6.0).items_center();
        match &d.kind {
            Kind::Float { .. } | Kind::Integer { .. } => {
                let step = step_of(&d.kind, &name);
                let integer = matches!(d.kind, Kind::Integer { .. });
                let current = value.as_f64().unwrap_or_default();
                let nudge = move |by: f64| {
                    let name = name.clone();
                    move |s: &mut State| {
                        let next = current + by * step;
                        let next = if integer { json!(next.round() as i64) } else { json!((next * 1000.0).round() / 1000.0) };
                        s.devtools.params.set(&name, next);
                    }
                };
                control = control.child(
                    row().h(30.0).radius(9.0).fill(c(p.surface_well)).items_center()
                        .child(el().key(format!("dev-param-{}-down", d.name)).size(30.0, 30.0).center().radius(9.0).hover(c(p.surface_hover)).on_press(nudge(-1.0)).child(ic("minus", 13.0, c(p.text_2))))
                        .child(el().w(56.0).center().child(text(shown(&value, "")).font(LABEL).color(c(p.text_1))))
                        .child(el().key(format!("dev-param-{}-up", d.name)).size(30.0, 30.0).center().radius(9.0).hover(c(p.surface_hover)).on_press(nudge(1.0)).child(ic("plus", 13.0, c(p.text_2)))),
                );
            }
            Kind::Bool => {
                let on = value.as_bool().unwrap_or(false);
                let name = d.name.clone();
                control = control.child(
                    el().key(format!("dev-param-{}", d.name)).size(36.0, 20.0).radius(10.0).fill(if on { c(p.accent) } else { c(p.slider_track) })
                        .on_press(move |s: &mut State| s.devtools.params.set(&name, json!(!on)))
                        .child(el().absolute(if on { 18.0 } else { 2.0 }, 2.0).size(16.0, 16.0).radius(8.0).fill(c(if on { p.switch_knob_on } else { p.switch_knob_off }))),
                );
            }
            Kind::Enum(options) => {
                for option in options {
                    let on = value.as_str() == Some(option.as_str());
                    let (name, option_value) = (d.name.clone(), option.clone());
                    control = control.child(
                        row().key(format!("dev-param-{}-{option}", d.name)).h(28.0).px(12.0).items_center().radius(14.0)
                            .fill(if on { c(p.accent_soft) } else { c(p.control_soft) })
                            .border(1.0, if on { c(p.accent_line) } else { Color::TRANSPARENT })
                            .hover(c(p.control_soft_hover))
                            .on_press(move |s: &mut State| s.devtools.params.set(&name, json!(option_value.clone())))
                            .child(text(option.clone()).font(LABEL).color(if on { c(p.accent_text) } else { c(p.text_1) })),
                    );
                }
            }
        }
        let reset_name = d.name.clone();
        let mut notes = vec![msg(s, &Msg::new("dev.params.default").with("value", shown(&d.default, &d.unit)))];
        if row_data.modified {
            notes.push(words(s, "dev.params.modified"));
        }
        if let Some(pending) = &row_data.pending {
            notes.push(msg(s, &Msg::new("dev.params.pending").with("value", shown(pending, &d.unit))));
            notes.push(words(s, "dev.params.restart"));
        }
        list = list.child(
            col().gap(6.0)
                .child(
                    row().items_center().gap(8.0)
                        .child(text(d.name.clone()).font(LABEL).color(c(p.text_1)))
                        .child(el().grow(1.0))
                        .child(text(shown(&row_data.effective, &d.unit)).font(SMALL).color(c(p.text_2)))
                        .child(el().key(format!("dev-param-{}-reset", d.name)).size(26.0, 26.0).radius(8.0).center().hover(c(p.surface_hover)).on_press(move |s: &mut State| {
                            s.devtools.params.error = s.devtools.params.registry.reset(&reset_name).err();
                            s.devtools.params.read_own();
                        }).child(ic("reset", 14.0, if row_data.modified { c(p.text_2) } else { c(p.text_disabled) }))),
                )
                .child(control)
                .child(text(notes.join("  ")).font(SMALL).color(c(p.text_3))),
        );
    }
    if let Some(error) = &params.error {
        list = list.child(text(error.clone()).font(SMALL).color(c(p.danger_text)));
    }
    let total = params.registry.len();
    list = list.child(text(msg(s, &Msg::new("dev.params.counts").with("from", usize::from(total > 0)).with("to", total).with("total", total))).font(SMALL).color(c(p.text_3)));
    list.key("dev-params-scroll").absolute(0.0, 0.0).w_full().h_full().scroll(ScrollSpec { stick_bottom: false })
}
