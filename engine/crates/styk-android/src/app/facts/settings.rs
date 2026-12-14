//! The `settings` section: the front-end preferences, each with its value now, and the Settings page while it is open.

use styk_core::settings::{page, SettingId};

use super::Sources;
use crate::wire::Writer;

/// The settings an interface applies itself (the core has no picture of them): the theme, the interface scale, the language.
const APPLIED: [SettingId; 5] = [SettingId::Theme, SettingId::UiScale, SettingId::UiScaleMode, SettingId::Locale, SettingId::OutlineHandles];

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let core = &sources.host.core;
    let settings = core.settings();
    // `SettingId::frontend()` in order, by index: nothing is collected on a turn.
    let first = SettingId::ALL.iter().position(|id| id.section() == styk_core::settings::frontend::SECTION).unwrap_or(SettingId::ALL.len());
    let count = SettingId::frontend().count();
    let screen = &sources.state.screens.settings;
    let touch = core.touch_active();
    let presentation = core.presentation();
    // The page costs only while it is open.
    let sections: Vec<&page::Section> = if screen.shown { page::sections(touch).collect() } else { Vec::new() };
    let section = if !screen.shown || !screen.query.is_empty() {
        ""
    } else if sections.iter().any(|section| section.id == screen.section) {
        screen.section.as_str()
    } else {
        sections.first().map_or("", |section| section.id)
    };
    let rows: Vec<page::Shown> = match (screen.shown, screen.query.is_empty()) {
        (false, _) => Vec::new(),
        (true, true) => page::section(settings, presentation, touch, section),
        (true, false) => page::search(settings, presentation, touch, &screen.query).into_iter().map(|(row, _)| row).collect(),
    };
    writer
        .root("Settings")
        .list("preferences", count, |i, rec| {
            let id = SettingId::ALL[first + i];
            let value = settings.value(id);
            // A switch or a word crosses without a copy; only a list is joined.
            rec.str("key", id.key()).str("value", &styk_core::settings::text(&value));
        })
        .bool("shown", screen.shown)
        .list("sections", sections.len(), |i, rec| {
            rec.str("id", sections[i].id).str("title", &presentation.label(&styk_core::i18n::Label::key(sections[i].title))).str("icon", sections[i].icon);
        })
        .str("section", section)
        .str("query", if screen.shown { &screen.query } else { "" })
        .list("rows", rows.len(), |i, rec| {
            let row = &rows[i];
            rec.str("key", row.id.key())
                .str("section", row.section)
                .str("section_title", &row.section_title)
                .str("group", &row.group)
                .str("label", &row.label)
                .str("hint", &row.hint)
                .u8("control", row.control.kind())
                .str("value", &row.value)
                .str("shown", &row.shown)
                .list("options", row.options.len(), |j, option| {
                    option.str("value", &row.options[j].0).str("label", &row.options[j].1);
                })
                .f64("min", row.min)
                .f64("max", row.max)
                .f64("step", row.step)
                .bool("default", row.default);
        })
        .list("applied", APPLIED.len(), |i, rec| {
            let value = settings.value(APPLIED[i]);
            rec.str("key", APPLIED[i].key()).str("value", &styk_core::settings::text(&value));
        })
        .done();
}
