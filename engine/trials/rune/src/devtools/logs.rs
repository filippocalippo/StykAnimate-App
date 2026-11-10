//! The log: the application's notices, the core's warnings and errors, the stage's faults and the tools' own events,
//! newest last, kept to [`KEPT`] lines. Filtered by level and by text; exported whole.

use super::on::words;
use crate::State;
use crate::ui::{SMALL, c, msg, segmented};
use rune::{El, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use std::collections::VecDeque;
use trial_shell::core::i18n::Msg;
use trial_shell::look::Palette;

/// Lines kept; the oldest go first.
pub const KEPT: usize = 4000;
/// Lines drawn at once: the newest that match.
const SHOWN: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    pub at_ms: f64,
    pub level: Level,
    pub module: &'static str,
    pub text: String,
}

#[derive(Default)]
pub struct Logs {
    pub lines: VecDeque<Line>,
    /// Lines that no longer fit.
    pub dropped: u64,
    /// 0 all, 1 errors, 2 warnings and errors, 3 information too.
    pub level: usize,
    pub filter: TextEdit,
}

impl Logs {
    pub fn push(&mut self, level: Level, module: &'static str, text: String, at_ms: f64) {
        if self.lines.len() == KEPT {
            self.lines.pop_front();
            self.dropped += 1;
        }
        self.lines.push_back(Line { at_ms, level, module, text });
    }

    fn matches(&self, line: &Line) -> bool {
        let level = match self.level {
            1 => line.level == Level::Error,
            2 => line.level <= Level::Warn,
            _ => true,
        };
        let needle = self.filter.text.trim();
        level && (needle.is_empty() || line.text.to_lowercase().contains(&needle.to_lowercase()) || line.module.contains(needle))
    }

    /// The whole log as text, oldest first.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            out.push_str(&format!("{:>10.1} ms  {:<5} {:<10} {}\n", line.at_ms, line.level.word(), line.module, line.text));
        }
        out
    }
}

/// Takes what happened since the last turn from its owners: the notice on show, the core's newest message, the
/// stage's fault.
pub fn collect(s: &mut State) {
    let now = s.devtools.now_ms();
    let message = s.session.core().overlays().messages().current().map(|m| (m.id, m.tone, m.key.clone(), m.text.clone()));
    if let Some((id, tone, key, words)) = message
        && s.devtools.message_seen != Some(id)
    {
        s.devtools.message_seen = Some(id);
        use trial_shell::core::overlay::messages::Tone;
        let level = match tone {
            Tone::Error => Level::Error,
            Tone::Warning => Level::Warn,
            _ => Level::Info,
        };
        s.devtools.logs.push(level, "core", format!("{words} ({key})"), now);
    }
    if let Some(fault) = s.session.stage().and_then(|stage| stage.fault()) {
        let words = format!("{fault:?}");
        if s.devtools.logs.lines.back().is_none_or(|last| last.text != words) {
            s.devtools.logs.push(Level::Error, "stage", words, now);
        }
    }
}

/// Enter in the filter field keeps the keyboard there; nothing else is the log's.
pub fn key(_s: &mut State, _event: &KeyEvent) -> bool {
    false
}

pub fn view(s: &State, body: El, p: &Palette) -> El {
    let logs = &s.devtools.logs;
    let labels = [words(s, "dev.level.all"), words(s, "dev.level.error"), words(s, "dev.level.warn"), words(s, "dev.level.info")];
    // The lines are filtered and built again only when a line arrives or the filter changes, not on every run of the view.
    let version = (logs.lines.len(), logs.dropped, logs.level, logs.filter.text.as_str(), crate::ui::look_key(s, p));
    let (list, counts) = (rune::memo::memo("dev-logs-list", &version, || lines(s, p).0), rune::memo::memo("dev-logs-counts", &version, || lines(s, p).1));
    body.child(
        col().absolute(0.0, 0.0).w_full().h_full().padding(12.0).gap(8.0)
            .child(
                row().gap(8.0).items_center()
                    .child(segmented("dev-logs-level", &labels, logs.level, 58.0, 30.0, None, p, |s, index| s.devtools.logs.level = index))
                    .child(
                        el().h(30.0).w(180.0).px(10.0).radius(9.0).fill(c(p.surface_well)).items_center().child(
                            text_input(&logs.filter, SMALL)
                                .key("dev-logs-filter")
                                .single_line()
                                .w_full()
                                .placeholder(words(s, "dev.logs.text"), c(p.text_placeholder))
                                .color(c(p.text_1))
                                .on_edit(|s: &mut State| &mut s.devtools.logs.filter)
                                .on_submit(|_: &mut State, tx: &mut Tx| tx.blur()),
                        ),
                    )
                    .child(el().grow(1.0))
                    .child(super::profiler::button("dev-logs-export", "export", &words(s, "dev.export.log"), true, p).on_press_tx(|s: &mut State, tx: &mut Tx| super::export::log(s, tx))),
            )
            .child(list)
            .child(row().gap(12.0).child(counts).child(if logs.dropped > 0 { text(msg(s, &Msg::new("dev.logs.dropped").with("count", logs.dropped.to_string()))).font(SMALL).color(c(p.warning_text)) } else { text("") })),
    )
}

/// The newest lines that match, and the words that count them.
fn lines(s: &State, p: &Palette) -> (El, El) {
    let logs = &s.devtools.logs;
    let matching: Vec<&Line> = logs.lines.iter().filter(|line| logs.matches(line)).collect();
    let first = matching.len().saturating_sub(SHOWN);
    let mut list = col().key("dev-logs-lines").w_full().grow(1.0).gap(2.0).scroll(ScrollSpec { stick_bottom: true });
    if matching.is_empty() {
        list = list.child(text(words(s, "dev.logs.empty")).font(SMALL).color(c(p.text_3)));
    }
    for line in &matching[first..] {
        let ink = match line.level {
            Level::Error => c(p.danger_text),
            Level::Warn => c(p.warning_text),
            Level::Info => c(p.text_2),
        };
        list = list.child(
            row().gap(8.0).w_full()
                .child(text(format!("{:>9.1}", line.at_ms / 1000.0)).font(SMALL).color(c(p.text_3)))
                .child(text(line.level.word()).font(SMALL).color(ink))
                .child(text(line.module).font(SMALL).color(c(p.text_3)))
                .child(text(line.text.clone()).font(SMALL).color(c(p.text_1)).grow(1.0).wrap()),
        );
    }
    let counts = msg(s, &Msg::new("dev.logs.counts").with("from", first + usize::from(!matching.is_empty())).with("to", matching.len()).with("total", logs.lines.len()));
    (list, text(counts).font(SMALL).color(c(p.text_3)))
}
