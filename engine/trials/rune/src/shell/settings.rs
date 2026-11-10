//! The Settings screen (Ctrl+,): today's tabs (Interface, Canvas, Animation, Shortcuts) and their groups, every row a
//! setting of the core (`styk_core::settings`). A row's choices and limits are the setting's schema; a change is
//! `Command::Settings(Set)`, stored through the storage service by the core's settings lane. Nothing is kept here but
//! which tab shows.

use crate::State;
use crate::ui::{BODY, HEAD, LABEL, SMALL, c, ic, msg};
use rune::{Color, El, ScrollSpec, Tx, col, el, row, text};
use trial_shell::core::commands::Command;
use trial_shell::core::i18n::Msg;
use trial_shell::core::settings::{Event, Schema, SettingId as S, schema};
use trial_shell::core::engine::Value;
use trial_shell::look::Palette;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Interface,
    Canvas,
    Animation,
    Shortcuts,
}

#[derive(Default)]
pub struct Local {
    pub tab: Tab,
}

/// One row: the setting, its words, and the words of its choices (catalogue keys).
struct Line {
    id: S,
    words: &'static str,
    choices: &'static [(&'static str, &'static str)],
}

const fn line(id: S, words: &'static str) -> Line {
    Line { id, words, choices: &[] }
}

const fn choose(id: S, words: &'static str, choices: &'static [(&'static str, &'static str)]) -> Line {
    Line { id, words, choices }
}

fn groups(tab: Tab) -> Vec<(&'static str, Vec<Line>)> {
    match tab {
        Tab::Interface => vec![
            ("settings.appearance", vec![choose(S::Theme, "settings.theme", &[("system", "settings.system"), ("light", "settings.light"), ("dark", "settings.dark")]), line(S::Locale, "settings.language"), line(S::UiScale, "settings.uiScale")]),
            ("settings.startup", vec![line(S::ShowHomeOnStartup, "settings.showHomeOnStartup")]),
            ("settings.touch", vec![
                choose(S::TouchInterface, "settings.touchInterface", &[("auto", "settings.touchAuto"), ("on", "settings.touchOn"), ("off", "settings.touchOff")]),
                choose(S::FingerDraw, "settings.fingerDraw", &[("auto", "settings.fingerDrawAuto"), ("always", "settings.fingerDrawAlways"), ("never", "settings.fingerDrawNever")]),
            ]),
            ("timeline.title", vec![choose(S::TimelineMode, "settings.timelineMode", &[("advanced", "timeline.advanced"), ("simple", "timeline.simple")])]),
        ],
        Tab::Canvas => vec![
            ("settings.navigation", vec![
                choose(S::CanvasZoomGesture, "settings.zoomGesture", &[("ctrl-scroll", "settings.zoomCtrlScroll"), ("scroll", "settings.zoomScroll")]),
                choose(S::SmoothZoom, "settings.smoothZoom", &[("auto", "settings.smoothZoomAuto"), ("on", "settings.smoothZoomOn"), ("off", "settings.smoothZoomOff")]),
                choose(S::MarqueeSelection, "settings.boxSelection", &[("bounds", "settings.boxBounds"), ("origins", "settings.boxOrigins")]),
            ]),
            ("settings.pasting", vec![choose(S::PasteDepth, "settings.pastedFigureDepth", &[("same", "settings.sameZIndexDefault"), ("front", "settings.inFront")])]),
            ("settings.duplication", vec![choose(S::AltDragDuplicate, "settings.altDragFigureRoot", &[("instance", "settings.linkedInstance"), ("unique", "settings.independentCopy")])]),
            ("settings.jointHandles", vec![line(S::ShowHandles, "settings.showHandles"), line(S::ShowUnselectedHandles, "settings.showUnselected"), line(S::AutoSizeHandles, "settings.autoSize"), line(S::OutlineHandles, "settings.outline"), line(S::HandleSize, "settings.handleRadius")]),
            ("settings.overlays", vec![line(S::ShowCamera, "settings.virtualCamera"), line(S::MotionPaths, "settings.motionPaths")]),
            ("settings.builder", vec![line(S::BuilderShowStaticHandles, "settings.staticHandles"), line(S::BuilderHighlightSegment, "settings.highlightSegment"), line(S::UseBuilderCanvasColor, "settings.construction"), line(S::BuilderCanvasColor, "settings.constructionColorShort")]),
        ],
        Tab::Animation => vec![
            ("settings.keyframes", vec![line(S::ReplaceKeyframesOnDrop, "settings.replaceOnDrop"), line(S::AutoKey, "timeline.autoKey")]),
            ("settings.playback", vec![
                choose(S::PlaybackQuality, "settings.playbackQuality", &[("normal", "previewQuality.normal100"), ("medium", "previewQuality.medium75"), ("low", "previewQuality.low50"), ("draft", "previewQuality.draft25"), ("auto", "previewQuality.automatic")]),
                line(S::LoopPlayback, "settings.loop"),
                line(S::FitViewOnPlayback, "settings.fitView"),
            ]),
            ("settings.recovery", vec![line(S::AutosaveSeconds, "settings.autosaveInterval")]),
        ],
        Tab::Shortcuts => Vec::new(),
    }
}

fn set(s: &mut State, id: S, value: Value) {
    let now = s.session.now();
    s.send(Command::Settings(Event::Set { id, value, now }));
}

fn t(s: &State, key: &str) -> String {
    msg(s, &Msg::owned(key.to_string()))
}

fn control(s: &State, item: &Line, p: &Palette) -> El {
    let id = item.id;
    let value = s.session.core().settings().value(id);
    let switch = |on: bool| {
        el().key(format!("setting-{id:?}")).size(36.0, 22.0).radius(11.0).fill(if on { c(p.accent) } else { c(p.control_soft) })
            .on_press(move |s: &mut State| set(s, id, Value::Bool(!on)))
            .child(el().absolute(if on { 16.0 } else { 2.0 }, 2.0).size(18.0, 18.0).radius(9.0).fill(if on { c(p.switch_knob_on) } else { c(p.switch_knob_off) }))
    };
    if !item.choices.is_empty() {
        let current = value.as_str().unwrap_or("").to_string();
        let mut options = row().gap(2.0).padding(2.0).radius(10.0).fill(c(p.control_soft));
        for (word, key) in item.choices {
            let on = current == *word;
            let word = *word;
            options = options.child(
                row().key(format!("setting-{id:?}-{word}")).h(28.0).px(10.0).items_center().radius(8.0)
                    .fill(if on { c(p.control_mode_thumb) } else { Color::TRANSPARENT })
                    .on_press(move |s: &mut State| set(s, id, Value::Str(word.into())))
                    .child(text(t(s, key)).font(LABEL).color(if on { c(p.on_control_mode_thumb) } else { c(p.text_2) })),
            );
        }
        return options;
    }
    match schema(id) {
        Schema::Owned | Schema::Switch(_) | Schema::Choice(..) => switch(value.as_bool().unwrap_or(false)),
        Schema::Number { min, max, step, .. } => {
            let n = value.as_f64().unwrap_or(min);
            let words = if id == S::AutosaveSeconds && n == 0.0 { t(s, "settings.autosaveOff") } else if id == S::UiScale { format!("{n:.0}%") } else if id == S::AutosaveSeconds { msg(s, &Msg::new("settings.seconds").with("count", n)) } else { format!("{n}") };
            row().gap(6.0).items_center()
                .child(stepper(format!("setting-{id:?}-less"), "minus", p).on_press(move |s: &mut State| set(s, id, Value::Num((n - step).max(min)))))
                .child(el().w(64.0).center().child(text(words).font(LABEL).color(c(p.text_1))))
                .child(stepper(format!("setting-{id:?}-more"), "plus", p).on_press(move |s: &mut State| set(s, id, Value::Num((n + step).min(max)))))
        }
        Schema::Color(_) => {
            let hex = value.as_str().unwrap_or("#ffffff").to_string();
            let rgb = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xffffff);
            row().gap(8.0).items_center()
                .child(el().size(22.0, 22.0).radius(6.0).border(1.0, c(p.line_2)).fill(crate::ui::rgb([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])))
                .child(text(hex).font(BODY).color(c(p.text_2)))
        }
        Schema::Language => {
            // Every language of the catalogue, each in its own name, as a list to choose from; the interface re-words
            // itself on the frame the choice lands.
            let current = value.as_str().unwrap_or("en").to_string();
            let chosen = current.clone();
            row().key("setting-locale").h(30.0).px(12.0).gap(6.0).items_center().radius(9.0).border(1.0, c(p.line_control)).hover(c(p.surface_hover))
                .on_press_tx(move |_s: &mut State, tx: &mut Tx| {
                    use crate::shell::popup::{OpenMenu as _, PopupMenu};
                    let locales = trial_shell::core::i18n::locales();
                    let menu = PopupMenu::picker(locales.iter().map(|(locale, _)| (locale.to_string(), language_name(locale))), &chosen);
                    tx.open_menu(menu, "setting-locale", |s: &mut State, picked, _tx| {
                        if let Some(locale) = picked {
                            set(s, S::Locale, Value::Str(locale.to_string().into()));
                        }
                    });
                })
                .child(text(language_name(&current)).font(LABEL).color(c(p.text_1)))
                .child(ic("chevron-down", 12.0, c(p.text_3)))
        }
    }
}

fn language_name(id: &str) -> String {
    trial_shell::core::settings::language_name(id).to_string()
}

fn stepper(key: String, glyph: &str, p: &Palette) -> El {
    el().key(key).size(28.0, 28.0).center().radius(8.0).fill(c(p.control_soft)).hover(c(p.control_soft_hover)).child(ic(glyph, 13.0, c(p.text_1)))
}

pub fn view(s: &State, p: &Palette) -> El {
    let tab = s.shell.settings.tab;
    let mut nav = col().w(200.0).gap(2.0).child(text(t(s, "settings.title")).font(HEAD).color(c(p.text_1))).child(el().h(12.0));
    for (one, key, glyph) in [(Tab::Interface, "settings.interface", "monitor"), (Tab::Canvas, "settings.canvas", "scene"), (Tab::Animation, "settings.animation", "play"), (Tab::Shortcuts, "settings.shortcuts", "keyboard")] {
        let on = one == tab;
        nav = nav.child(
            row().key(format!("settings-tab-{key}")).h(34.0).px(10.0).gap(10.0).items_center().radius(9.0)
                .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT }).hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| s.shell.settings.tab = one)
                .child(ic(glyph, 15.0, if on { c(p.accent_text) } else { c(p.text_2) }))
                .child(text(t(s, key)).font(LABEL).color(if on { c(p.text_1) } else { c(p.text_2) })),
        );
    }
    let mut content = col().gap(20.0);
    if tab == Tab::Shortcuts {
        content = content.child(row().key("settings-open-shortcuts").h(36.0).px(14.0).gap(8.0).items_center().radius(18.0).border(1.0, c(p.line_2)).hover(c(p.surface_hover))
            .on_press(|s: &mut State| s.shell.page = super::Page::Shortcuts)
            .child(ic("keyboard", 15.0, c(p.text_1)))
            .child(text(t(s, "menu.shortcuts")).font(LABEL).color(c(p.text_1))));
    }
    for (title, lines) in groups(tab) {
        let mut card = col().radius(14.0).fill(c(p.surface)).border(1.0, c(p.line_1));
        let count = lines.len();
        for (index, item) in lines.iter().enumerate() {
            let mut one = row().min_h(52.0).px(16.0).py(8.0).gap(16.0).items_center().child(text(t(s, item.words)).font(LABEL).color(c(p.text_1)).grow(1.0).wrap()).child(control(s, item, p));
            if index + 1 < count {
                one = one.border_sides([0.0, 0.0, 1.0, 0.0], c(p.line_1));
            }
            card = card.child(one);
        }
        content = content.child(col().gap(8.0).child(text(t(s, title)).font(SMALL).color(c(p.text_3))).child(card));
    }
    let panel = row().key("settings").w(860.0).h((s.window[1] - 120.0).min(720.0)).padding(24.0).gap(24.0).radius(20.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(12.0, 40.0, Color::BLACK.alpha(0.35))
        .on_press(|_: &mut State| {})
        .child(nav)
        .child(col().grow(1.0).min_w(0.0).h_full().gap(12.0)
            .child(row().items_center().child(el().grow(1.0)).child(super::palette::close_x(p)))
            .child(col().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(content)));
    el().key("settings-backdrop").absolute(0.0, 0.0).w_full().h_full().fill(c(p.surface_backdrop)).center().on_press(|s: &mut State| s.shell.page = super::Page::None).child(panel)
}
