//! The Settings page as one declarative table: sections, their groups, and each setting's row (its label, hint, control
//! and the devices it shows on), the rows of today's Settings dialog (`src/settings.mjs`, `tabHTML`) by today's catalogue
//! keys, with what a phone or a tablet adds ([`super::frontend`]). An interface draws a section from [`section`] and a
//! search from [`search`] (which the command palette also reads); it composes nothing and stores nothing: a control's
//! change is `Settings::set` through the one mutation path, by the row's setting.
//!
//! Left out on purpose: the desktop's Shortcuts tab (custom key bindings), Feedback and Privacy (network features not on a
//! phone), and the panel-layout reset (docking). Rows only a mouse, a wheel or a window has are marked [`Devices::Desktop`].

use super::{schema, text, Schema, SettingId, Settings};
use crate::i18n::{Label, Msg, Presentation};
use crate::palette::{fuzzy_match, Match};

/// What a row's control is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// On or off.
    Switch,
    /// One of the setting's words, each with its label's catalogue key.
    Choice(&'static [(&'static str, &'static str)]),
    /// A number on a slider, over the setting's range and step; its value is shown with this suffix (`%`, `px`).
    Slider { suffix: &'static str },
    /// One of these numbers (the recovery interval's presets), each labelled by [`number_label`].
    Presets(&'static [f64]),
    /// A colour, `#rrggbb`.
    Color,
    /// A language of the catalogue, each named in its own words.
    Language,
}

impl Control {
    /// The kind as it crosses to an interface: 0 switch, 1 choice, 2 slider, 3 presets, 4 colour, 5 language.
    pub fn kind(self) -> u8 {
        match self {
            Control::Switch => 0,
            Control::Choice(_) => 1,
            Control::Slider { .. } => 2,
            Control::Presets(_) => 3,
            Control::Color => 4,
            Control::Language => 5,
        }
    }
}

/// Where a row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Devices {
    All,
    /// Only with a mouse and a window (the wheel's zoom, the touch interface's own switch).
    Desktop,
    /// Only in the touch interface (a phone or a tablet).
    Touch,
}

impl Devices {
    fn shows(self, touch: bool) -> bool {
        match self {
            Devices::All => true,
            Devices::Desktop => !touch,
            Devices::Touch => touch,
        }
    }
}

/// One setting's row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub id: SettingId,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub control: Control,
    pub devices: Devices,
}

const fn row(id: SettingId, label: &'static str, control: Control) -> Row {
    Row { id, label, hint: None, control, devices: Devices::All }
}

/// A titled group of rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    pub title: &'static str,
    pub rows: &'static [Row],
}

/// A section of the page (today's tabs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub id: &'static str,
    pub title: &'static str,
    /// Its glyph in the design system's icon table.
    pub icon: &'static str,
    pub groups: &'static [Group],
}

use SettingId as S;

const SWITCH: Control = Control::Switch;
const ON_OFF_AUTO: &[(&str, &str)] = &[("auto", "settings.touchAuto"), ("on", "settings.touchOn"), ("off", "settings.touchOff")];

/// Every section, in the order the page lists them.
pub const SECTIONS: &[Section] = &[
    Section {
        id: "interface",
        title: "settings.interface",
        icon: "sliders",
        groups: &[
            Group {
                title: "settings.appearance",
                rows: &[
                    row(S::Theme, "settings.theme", Control::Choice(&[("system", "settings.system"), ("light", "settings.light"), ("dark", "settings.dark")])),
                    row(S::Locale, "settings.language", Control::Language),
                    row(S::UiScaleMode, "settings.uiScale", Control::Choice(&[("auto", "settings.autoScale"), ("manual", "settings.customScale")])),
                    row(S::UiScale, "settings.uiScale", Control::Slider { suffix: "%" }),
                ],
            },
            Group { title: "settings.startup", rows: &[Row { hint: Some("settings.showHomeOnStartupNote"), ..row(S::ShowHomeOnStartup, "settings.showHomeOnStartup", SWITCH) }] },
            Group {
                title: "settings.touch",
                rows: &[
                    Row { hint: Some("settings.touchInterfaceNote"), devices: Devices::Desktop, ..row(S::TouchInterface, "settings.touchInterface", Control::Choice(ON_OFF_AUTO)) },
                    Row {
                        hint: Some("settings.fingerDrawNote"),
                        ..row(S::FingerDraw, "settings.fingerDraw", Control::Choice(&[("auto", "settings.fingerDrawAuto"), ("always", "settings.fingerDrawAlways"), ("never", "settings.fingerDrawNever")]))
                    },
                ],
            },
            Group {
                title: "native.settings.device",
                rows: &[
                    Row { hint: Some("native.settings.handNote"), devices: Devices::Touch, ..row(S::Hand, "native.settings.hand", Control::Choice(&[("right", "native.settings.handRight"), ("left", "native.settings.handLeft")])) },
                    Row { devices: Devices::Touch, ..row(S::TimelineRows, "native.settings.timelineRows", Control::Choice(&[("fit", "native.settings.timelineRowsFit"), ("one", "native.settings.timelineRowsOne")])) },
                    Row { hint: Some("native.settings.hapticsNote"), devices: Devices::Touch, ..row(S::Haptics, "native.settings.haptics", SWITCH) },
                    Row { hint: Some("native.settings.teachNote"), devices: Devices::Touch, ..row(S::Teach, "native.settings.teach", SWITCH) },
                    Row { devices: Devices::Touch, ..row(S::DimAtNight, "native.settings.dimAtNight", SWITCH) },
                ],
            },
            Group { title: "timeline.title", rows: &[row(S::TimelineMode, "settings.timelineMode", Control::Choice(&[("advanced", "timeline.advanced"), ("simple", "timeline.simple")]))] },
        ],
    },
    Section {
        id: "canvas",
        title: "settings.canvas",
        icon: "frame",
        groups: &[
            Group {
                title: "settings.navigation",
                rows: &[
                    Row { devices: Devices::Desktop, ..row(S::CanvasZoomGesture, "settings.zoomGesture", Control::Choice(&[("ctrl-scroll", "settings.zoomCtrlScroll"), ("scroll", "settings.zoomScroll")])) },
                    Row {
                        hint: Some("settings.smoothZoomNote"),
                        devices: Devices::Desktop,
                        ..row(S::SmoothZoom, "settings.smoothZoom", Control::Choice(&[("auto", "settings.smoothZoomAuto"), ("on", "settings.smoothZoomOn"), ("off", "settings.smoothZoomOff")]))
                    },
                    row(S::MarqueeSelection, "settings.boxSelection", Control::Choice(&[("bounds", "settings.boxBounds"), ("origins", "settings.boxOrigins")])),
                ],
            },
            Group {
                title: "settings.pasting",
                rows: &[Row {
                    hint: Some("settings.chooseWhetherPastedFiguresKeepTheirCopiedDepth"),
                    ..row(S::PasteDepth, "settings.pastedFigureDepth", Control::Choice(&[("same", "settings.sameZIndexDefault"), ("front", "settings.inFront")]))
                }],
            },
            Group {
                title: "settings.duplication",
                rows: &[Row {
                    hint: Some("settings.linkedInstancesShareFigureEditsMadeInBuild"),
                    ..row(S::AltDragDuplicate, "settings.altDragFigureRoot", Control::Choice(&[("instance", "settings.linkedInstance"), ("unique", "settings.independentCopy")]))
                }],
            },
            Group {
                title: "settings.jointHandles",
                rows: &[
                    row(S::ShowHandles, "settings.showHandles", SWITCH),
                    row(S::ShowUnselectedHandles, "settings.showUnselected", SWITCH),
                    row(S::AutoSizeHandles, "settings.autoSize", SWITCH),
                    row(S::OutlineHandles, "settings.outline", SWITCH),
                    row(S::HandleSize, "settings.handleRadius", Control::Slider { suffix: "px" }),
                ],
            },
            Group { title: "settings.overlays", rows: &[row(S::ShowCamera, "settings.virtualCamera", SWITCH), row(S::MotionPaths, "settings.motionPaths", SWITCH)] },
            Group {
                title: "settings.builder",
                rows: &[
                    row(S::BuilderShowStaticHandles, "settings.staticHandles", SWITCH),
                    row(S::BuilderHighlightSegment, "settings.highlightSegment", SWITCH),
                    row(S::UseBuilderCanvasColor, "settings.construction", SWITCH),
                    row(S::BuilderCanvasColor, "settings.constructionColorShort", Control::Color),
                ],
            },
        ],
    },
    Section {
        id: "animation",
        title: "settings.animation",
        icon: "play",
        groups: &[
            Group { title: "settings.keyframes", rows: &[Row { hint: Some("settings.replaceOnDropNote"), ..row(S::ReplaceKeyframesOnDrop, "settings.replaceOnDrop", SWITCH) }] },
            Group {
                title: "settings.playback",
                rows: &[
                    Row {
                        hint: Some("settings.playbackQualityNote"),
                        ..row(
                            S::PlaybackQuality,
                            "settings.playbackQuality",
                            Control::Choice(&[("normal", "previewQuality.normal100"), ("medium", "previewQuality.medium75"), ("low", "previewQuality.low50"), ("draft", "previewQuality.draft25"), ("auto", "previewQuality.automatic")]),
                        )
                    },
                    row(S::LoopPlayback, "settings.loop", SWITCH),
                    Row { hint: Some("settings.fitViewNote"), ..row(S::FitViewOnPlayback, "settings.fitView", SWITCH) },
                ],
            },
            Group { title: "settings.recovery", rows: &[Row { hint: Some("settings.autosaveNote"), ..row(S::AutosaveSeconds, "settings.autosaveInterval", Control::Presets(&[0.0, 2.5, 5.0, 10.0, 30.0, 60.0])) }] },
        ],
    },
    Section {
        id: "gestures",
        title: "native.settings.gestures",
        icon: "hand",
        groups: &[Group {
            title: "native.settings.gestures",
            rows: &[
                Row { devices: Devices::Touch, ..row(S::GestureMultiTap, "native.settings.gesture.multiTap", SWITCH) },
                Row { devices: Devices::Touch, ..row(S::GestureDoubleTapFit, "native.settings.gesture.doubleTapFit", SWITCH) },
                Row { devices: Devices::Touch, ..row(S::GestureTapCycle, "native.settings.gesture.tapCycle", SWITCH) },
                Row { devices: Devices::Touch, ..row(S::GestureFourFingerTap, "native.settings.gesture.fourFingerTap", SWITCH) },
                Row { devices: Devices::Touch, ..row(S::GestureFlick, "native.settings.gesture.flick", SWITCH) },
            ],
        }],
    },
];

/// A number of the recovery interval as today's dialog words it: Off, a number of seconds, a minute.
pub fn number_label(seconds: f64) -> Msg {
    if seconds == 0.0 {
        Msg::new("settings.autosaveOff")
    } else if seconds == 60.0 {
        Msg::new("settings.minute")
    } else {
        Msg::new("settings.seconds").with("count", seconds)
    }
}

/// A row as an interface shows it, in its language.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub section: &'static str,
    pub section_title: String,
    pub group: String,
    pub id: SettingId,
    pub label: String,
    /// Empty when the row has none.
    pub hint: String,
    pub control: Control,
    /// Its value now in the text form `SetSetting` takes.
    pub value: String,
    /// The value as the row shows it (`120%`, `5px`, `2.5 seconds`, a language's name, an option's label).
    pub shown: String,
    /// A choice's, the presets' or the languages' options: the value in text form and its label.
    pub options: Vec<(String, String)>,
    /// A slider's range and step (zero otherwise).
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// It holds its default (a reset would change nothing).
    pub default: bool,
}

fn shown(section: &Section, group: &Group, row: &Row, settings: &Settings, presentation: &Presentation) -> Shown {
    let value = settings.value(row.id);
    let value_text = text(&value).into_owned();
    let options: Vec<(String, String)> = match row.control {
        Control::Choice(words) => words.iter().map(|(word, key)| (word.to_string(), presentation.label(&Label::key(key)))).collect(),
        Control::Presets(numbers) => {
            let mut numbers = numbers.to_vec();
            // Today's dialog keeps a value that is not a preset as an option of its own.
            if let Some(current) = value.as_f64().filter(|current| !numbers.contains(current)) {
                numbers.push(current);
            }
            numbers.iter().map(|number| (text(&styk_doc::Value::Num(*number)).into_owned(), presentation.text(&number_label(*number)))).collect()
        }
        Control::Language => super::LANGUAGES.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect(),
        Control::Switch | Control::Slider { .. } | Control::Color => Vec::new(),
    };
    let (min, max, step) = match schema(row.id) {
        Schema::Number { min, max, step, .. } if matches!(row.control, Control::Slider { .. }) => (min, max, step),
        _ => (0.0, 0.0, 0.0),
    };
    let shown_text = match row.control {
        Control::Slider { suffix } => format!("{}{suffix}", presentation.number(value.as_f64().unwrap_or(0.0))),
        Control::Switch | Control::Color => value_text.clone(),
        _ => options.iter().find(|(option, _)| *option == value_text).map(|(_, label)| label.clone()).unwrap_or_else(|| value_text.clone()),
    };
    Shown {
        section: section.id,
        section_title: presentation.label(&Label::key(section.title)),
        group: presentation.label(&Label::key(group.title)),
        id: row.id,
        label: presentation.label(&Label::key(row.label)),
        hint: row.hint.map(|hint| presentation.label(&Label::key(hint))).unwrap_or_default(),
        control: row.control,
        value: value_text,
        shown: shown_text,
        options,
        min,
        max,
        step,
        default: value == super::default_value(row.id),
    }
}

/// The sections an interface lists (those with a row on this kind of device), in order.
pub fn sections(touch: bool) -> impl Iterator<Item = &'static Section> {
    SECTIONS.iter().filter(move |section| section.groups.iter().any(|group| group.rows.iter().any(|row| row.devices.shows(touch))))
}

/// The rows of section `id` on this kind of device (`touch`: a phone or a tablet), in order; none for an unknown id.
pub fn section(settings: &Settings, presentation: &Presentation, touch: bool, id: &str) -> Vec<Shown> {
    let Some(section) = SECTIONS.iter().find(|section| section.id == id) else { return Vec::new() };
    section.groups.iter().flat_map(|group| group.rows.iter().filter(|row| row.devices.shows(touch)).map(move |row| (group, row))).map(|(group, row)| shown(section, group, row, settings, presentation)).collect()
}

/// The rows that match `query` on this kind of device, best first: by their label, or (counting less) by their hint, group
/// and section words. Each with its match, whose ranges are in the label.
pub fn search(settings: &Settings, presentation: &Presentation, touch: bool, query: &str) -> Vec<(Shown, Match)> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(Shown, Match)> = Vec::new();
    for section in SECTIONS {
        for group in section.groups {
            for row in group.rows.iter().filter(|row| row.devices.shows(touch)) {
                let made = shown(section, group, row, settings, presentation);
                let matched = fuzzy_match(query, &made.label).or_else(|| {
                    let words = format!("{} {} {} {}", made.label, made.hint, made.group, made.section_title);
                    fuzzy_match(query, &words).map(|other| Match { score: other.score * 0.6, ranges: Vec::new() })
                });
                if let Some(matched) = matched {
                    if !found.iter().any(|(seen, _)| seen.id == made.id) {
                        found.push((made, matched));
                    }
                }
            }
        }
    }
    found.sort_by(|(_, a), (_, b)| b.score.total_cmp(&a.score));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_row() -> impl Iterator<Item = (&'static Section, &'static Group, &'static Row)> {
        SECTIONS.iter().flat_map(|section| section.groups.iter().flat_map(move |group| group.rows.iter().map(move |row| (section, group, row))))
    }

    #[test]
    fn every_label_and_option_is_a_catalogue_message_and_every_choice_a_word_its_setting_holds() {
        let presentation = Presentation::english();
        for (section, group, row) in every_row() {
            for key in [section.title, group.title, row.label].into_iter().chain(row.hint) {
                assert_ne!(presentation.label(&Label::key(key)), key, "{key} is in the catalogue");
            }
            if let Control::Choice(words) = row.control {
                for (word, key) in words {
                    assert!(super::super::parse(row.id, word).is_some(), "{} holds {word}", row.id.key());
                    assert_ne!(presentation.label(&Label::key(key)), *key, "{key} is in the catalogue");
                }
            }
            if let Control::Slider { .. } = row.control {
                assert!(matches!(schema(row.id), Schema::Number { .. }), "{} is a number", row.id.key());
            }
        }
    }

    #[test]
    fn todays_settings_and_the_phones_are_each_on_the_page_once() {
        let rows: Vec<SettingId> = every_row().map(|(_, _, row)| row.id).collect();
        for id in [S::Theme, S::Locale, S::UiScale, S::ShowHomeOnStartup, S::TouchInterface, S::FingerDraw, S::TimelineMode, S::CanvasZoomGesture, S::SmoothZoom, S::MarqueeSelection, S::PasteDepth, S::AltDragDuplicate,
            S::ShowHandles, S::ShowUnselectedHandles, S::AutoSizeHandles, S::OutlineHandles, S::HandleSize, S::ShowCamera, S::MotionPaths, S::BuilderShowStaticHandles, S::BuilderHighlightSegment,
            S::UseBuilderCanvasColor, S::BuilderCanvasColor, S::ReplaceKeyframesOnDrop, S::PlaybackQuality, S::LoopPlayback, S::FitViewOnPlayback, S::AutosaveSeconds, S::Hand, S::Haptics, S::Teach, S::GestureMultiTap] {
            assert_eq!(rows.iter().filter(|row| **row == id).count(), 1, "{} is on the page once", id.key());
        }
    }

    #[test]
    fn a_phone_sees_its_rows_and_not_the_wheels_and_a_desktop_the_reverse() {
        let (settings, presentation) = (Settings::default(), Presentation::english());
        let ids = |touch, id| section(&settings, &presentation, touch, id).iter().map(|row| row.id).collect::<Vec<_>>();
        assert!(ids(true, "interface").contains(&S::Hand) && !ids(true, "interface").contains(&S::TouchInterface));
        assert!(!ids(false, "interface").contains(&S::Hand) && ids(false, "interface").contains(&S::TouchInterface));
        assert!(!ids(true, "canvas").contains(&S::CanvasZoomGesture));
        assert_eq!(sections(true).map(|section| section.id).collect::<Vec<_>>(), ["interface", "canvas", "animation", "gestures"]);
        assert_eq!(sections(false).map(|section| section.id).collect::<Vec<_>>(), ["interface", "canvas", "animation"]);
    }

    #[test]
    fn a_row_shows_its_value_its_options_and_whether_it_is_the_default() {
        let mut settings = Settings::default();
        let presentation = Presentation::english();
        let find = |settings: &Settings, section_id: &str, id| section(settings, &presentation, true, section_id).into_iter().find(|row| row.id == id).unwrap();
        let theme = find(&settings, "interface", S::Theme);
        assert_eq!((theme.value.as_str(), theme.control.kind(), theme.options.len(), theme.default), ("system", 1, 3, true));
        assert_eq!(theme.shown, presentation.label(&Label::key("settings.system")));
        let scale = find(&settings, "interface", S::UiScale);
        assert_eq!((scale.min, scale.max, scale.step, scale.shown.as_str()), (75.0, 200.0, 5.0, "100%"));
        settings.set(S::AutosaveSeconds, styk_doc::Value::Num(45.0)).unwrap();
        let autosave = find(&settings, "animation", S::AutosaveSeconds);
        assert_eq!(autosave.options.len(), 7, "a value that is not a preset is an option of its own, as today");
        assert_eq!(autosave.value, "45");
        assert!(!autosave.default);
        assert_eq!(find(&settings, "animation", S::AutosaveSeconds).options[0].1, presentation.text(&Msg::new("settings.autosaveOff")));
        let language = find(&settings, "interface", S::Locale);
        assert_eq!(language.shown, "English");
    }

    #[test]
    fn a_search_finds_rows_by_their_label_first_then_by_their_other_words() {
        let (settings, presentation) = (Settings::default(), Presentation::english());
        let ids = |touch, query| search(&settings, &presentation, touch, query).into_iter().map(|(row, _)| row.id).collect::<Vec<_>>();
        let theme = ids(true, "theme");
        assert_eq!(theme.first(), Some(&S::Theme));
        assert!(ids(true, "haptics").contains(&S::Haptics));
        assert!(!ids(false, "haptics").contains(&S::Haptics), "a desktop has no haptics row");
        assert!(ids(true, "zzzz").is_empty());
        assert!(ids(true, "").is_empty());
    }
}
