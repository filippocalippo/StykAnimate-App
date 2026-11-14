//! The command palette, and the phone's "All tools" page built from it: every command a person can run, grouped by the
//! registry's categories in today's order, each with its label, glyph, state, how it is done on a phone, and, for what a
//! phone does not have, the reason; a search over the commands, the Settings rows and "Go to frame", ranked as today's
//! palette ranks (`src/ui/command-registry.mjs`: `fuzzyMatch`, `list`), with the recent commands first.
//!
//! The matching and ranking are plain functions ([`fuzzy_match`], [`rank`]); [`Core::tools`] composes the page from the
//! registry's states ([`crate::command_states`]), the Settings table ([`crate::settings::page`]) and the recent commands,
//! which are a setting (`recentCommands`), so they survive a restart. Running a tile records it ([`Core::run_tool`]).

use crate::commands::{CommandId, Requirement};

/// A match of a query in a text: its score (higher is better) and the matched ranges, as `[start, end)` indices of the
/// text's characters (code points).
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub score: f64,
    pub ranges: Vec<[usize; 2]>,
}

/// One character folded as today's `fold`: its first canonical part (the letter without its accent), lower case.
fn fold_char(c: char) -> char {
    #[cfg(feature = "engine")]
    let base = {
        let mut first = None;
        unicode_normalization::char::decompose_canonical(c, |part| {
            first.get_or_insert(part);
        });
        first.unwrap_or(c)
    };
    #[cfg(not(feature = "engine"))]
    let base = c;
    base.to_lowercase().next().unwrap_or(base)
}

fn word_start(chars: &[char], index: usize) -> bool {
    index == 0 || matches!(chars[index - 1], '-' | '_' | '/' | '(' | '.' | '·' | ',' | ':') || chars[index - 1].is_whitespace()
}

fn find(haystack: &[char], word: &[char], from: usize) -> Option<usize> {
    if word.is_empty() || word.len() > haystack.len() {
        return None;
    }
    (from..=haystack.len() - word.len()).find(|&at| haystack[at..at + word.len()] == *word)
}

fn merge(mut ranges: Vec<[usize; 2]>) -> Vec<[usize; 2]> {
    ranges.sort_by_key(|range| range[0]);
    let mut merged: Vec<[usize; 2]> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range[0] <= last[1] => last[1] = last[1].max(range[1]),
            _ => merged.push(range),
        }
    }
    merged
}

/// Matches `query` against `text` as today's palette does: every word of the query as a substring (whole words and word
/// starts score more, an exact label most), else the query's letters in order as an abbreviation of word starts and runs
/// ("fh" is "Flip horizontally"; a query of four letters or fewer only so). Case and accents are ignored. `None` when it
/// does not match; an empty query matches everything with no score.
pub fn fuzzy_match(query: &str, text: &str) -> Option<Match> {
    let needle: Vec<char> = query.trim().chars().map(fold_char).collect();
    let haystack: Vec<char> = text.chars().map(fold_char).collect();
    if needle.is_empty() {
        return Some(Match { score: 0.0, ranges: Vec::new() });
    }
    if haystack.is_empty() {
        return None;
    }
    let joined: String = needle.iter().collect();
    let words: Vec<Vec<char>> = joined.split_whitespace().map(|word| word.chars().collect()).collect();
    let mut score = 0.0;
    let mut ranges = Vec::new();
    let mut every = true;
    for word in &words {
        let (mut at, mut best): (Option<usize>, Option<usize>) = (None, None);
        while let Some(found) = find(&haystack, word, at.map_or(0, |at| at + 1)) {
            at = Some(found);
            if best.is_none_or(|best| word_start(&haystack, found) && !word_start(&haystack, best)) {
                best = Some(found);
            }
            if word_start(&haystack, found) {
                break;
            }
        }
        let Some(best) = best else {
            every = false;
            break;
        };
        score += 10.0 * word.len() as f64 + if best == 0 { 30.0 } else if word_start(&haystack, best) { 20.0 } else { 0.0 };
        ranges.push([best, best + word.len()]);
    }
    if every {
        let exact = if words.len() == 1 && needle.len() == haystack.len() { 40.0 } else { 0.0 };
        return Some(Match { score: score + exact - haystack.len() as f64 * 0.05, ranges: merge(ranges) });
    }
    // An abbreviation: the query's characters in order, mostly at word starts or in runs.
    let compact: Vec<char> = needle.iter().copied().filter(|c| !c.is_whitespace()).collect();
    let mut found: Vec<usize> = Vec::with_capacity(compact.len());
    let (mut index, mut bonus) = (0usize, 0.0);
    for &character in &compact {
        let at = (index..haystack.len()).find(|&i| haystack[i] == character && word_start(&haystack, i)).or_else(|| (index..haystack.len()).find(|&i| haystack[i] == character))?;
        bonus += if word_start(&haystack, at) { 6.0 } else if found.last().is_some_and(|&last| last + 1 == at) { 4.0 } else { 0.0 };
        found.push(at);
        index = at + 1;
    }
    if bonus < compact.len() as f64 * 3.0 {
        return None;
    }
    if compact.len() <= 4 && !found.iter().enumerate().all(|(i, &at)| word_start(&haystack, at) || (i > 0 && found[i - 1] + 1 == at)) {
        return None;
    }
    Some(Match { score: bonus - haystack.len() as f64 * 0.05, ranges: merge(found.into_iter().map(|at| [at, at + 1]).collect()) })
}

/// The registry's categories in today's order (`COMMAND_CATEGORIES`), with their titles' catalogue keys.
pub const CATEGORIES: &[(&str, &str)] = &[
    ("file", "menu.file"),
    ("edit", "menu.edit"),
    ("view", "menu.view"),
    ("animation", "overlays.category.animation"),
    ("figure", "overlays.category.figure"),
    ("build", "overlays.category.build"),
    ("camera", "overlays.category.camera"),
    ("tools", "overlays.category.tools"),
    ("drawing", "overlays.category.drawing"),
    ("canvas", "overlays.category.canvas"),
    ("export", "overlays.category.export"),
    ("help", "menu.help"),
    ("app", "overlays.category.app"),
];

/// Where a category stands in [`CATEGORIES`] (an unknown one after them all).
pub fn category_order(category: &str) -> usize {
    CATEGORIES.iter().position(|(id, _)| *id == category).unwrap_or(99)
}

/// A command the palette lists: in the palette and not an alias (today's `palette !== false && !aliasOf`).
pub fn listed(id: CommandId) -> bool {
    let info = id.info();
    info.palette && info.alias_of.is_none()
}

/// What a palette row is ranked by.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub id: CommandId,
    /// Its label in the interface's language.
    pub label: &'a str,
    /// It can run now: a command that cannot stays findable, below those that can.
    pub enabled: bool,
}

/// The palette's rows for `query`, best first, as today's `list`: with no query the recent commands lead, then every
/// command in category and registry order; with one, the matches by score (a match in the keywords counts 0.6, one that
/// cannot run now half, a recent command 8 more). Each row is the candidate's index and its match (`None` without a query).
pub fn rank(candidates: &[Candidate], query: &str, recent: &[CommandId]) -> Vec<(usize, Option<Match>)> {
    let recency = |id: CommandId| recent.iter().position(|other| *other == id).unwrap_or(usize::MAX);
    let position = |id: CommandId| CommandId::ALL.iter().position(|other| *other == id).unwrap_or(usize::MAX);
    if query.trim().is_empty() {
        let mut rows: Vec<(usize, Option<Match>)> = (0..candidates.len()).map(|index| (index, None)).collect();
        rows.sort_by_key(|(index, _)| {
            let id = candidates[*index].id;
            (recency(id), category_order(id.info().category), position(id))
        });
        return rows;
    }
    let mut rows: Vec<(usize, Match)> = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let keywords = candidate.id.info().keywords;
        let found = fuzzy_match(query, candidate.label).or_else(|| {
            // A keyword on its own, or words spread over the label and the keywords ("flip mirror").
            let spread = std::iter::once(candidate.label).chain(keywords.iter().copied()).collect::<Vec<_>>().join(" ");
            keywords.iter().map(|keyword| fuzzy_match(query, keyword)).chain(std::iter::once(fuzzy_match(query, &spread)))
                .flatten()
                .max_by(|a, b| a.score.total_cmp(&b.score))
                .map(|best| Match { score: best.score * 0.6, ranges: Vec::new() })
        });
        if let Some(mut found) = found {
            found.score = if candidate.enabled { found.score } else { found.score / 2.0 } + if recent.contains(&candidate.id) { 8.0 } else { 0.0 };
            rows.push((index, found));
        }
    }
    rows.sort_by(|(a, x), (b, y)| y.score.total_cmp(&x.score).then(recency(candidates[*a].id).cmp(&recency(candidates[*b].id))).then(position(candidates[*a].id).cmp(&position(candidates[*b].id))));
    rows.into_iter().map(|(index, found)| (index, Some(found))).collect()
}

/// Why a command is not on a phone: the catalogue key of the reason a tile shows, or `None` when a phone has it. A
/// command whose feature is not built yet is not one of these: it stays in its group, disabled, "not in this version yet".
pub fn absent_on_phone(id: CommandId) -> Option<&'static str> {
    use CommandId as C;
    let info = id.info();
    if info.requires.iter().any(|r| matches!(r, Requirement::Desktop | Requirement::NewWindow)) {
        return Some("native.tools.absent.window");
    }
    if info.requires.iter().any(|r| matches!(r, Requirement::Updates | Requirement::UpdateReady)) {
        return Some("native.tools.absent.store");
    }
    if info.requires.contains(&Requirement::RecentFiles) {
        return Some("native.tools.absent.home");
    }
    if info.requires.contains(&Requirement::Feedback) {
        return Some("native.tools.absent.later");
    }
    match id {
        C::Help | C::FocusNextRegion | C::FocusPreviousRegion | C::HandleLeft | C::HandleRight | C::HandleUp | C::HandleDown | C::MoveLeft | C::MoveRight | C::MoveUp
        | C::MoveDown | C::HandleEditHold | C::IsolateHold | C::DepthHold => Some("native.tools.absent.keyboard"),
        C::LayoutFocus | C::LayoutReset | C::LayoutArrange | C::LayoutUndo | C::LayoutMenu | C::PanelHideProperties | C::PanelHideVfx | C::PanelHideLibrary => Some("native.tools.absent.panels"),
        C::Performance | C::Website | C::Donate | C::Tutorials | C::TutorialLeave | C::Privacy => Some("native.tools.absent.later"),
        _ => None,
    }
}

/// How a command is done on a phone besides its tile, as the mockup's gesture table says (a gesture or a place on the
/// screen): the catalogue key, or `None` when its tile is the way.
pub fn how_on_phone(id: CommandId) -> Option<&'static str> {
    use CommandId as C;
    Some(match id {
        C::Undo => "native.tools.how.undo",
        C::Redo => "native.tools.how.redo",
        C::Play => "native.tools.how.play",
        C::PreviousFrame | C::NextFrame => "native.tools.how.step",
        C::AddFrame => "native.tools.how.addFrame",
        C::ToggleOnion => "native.tools.how.onion",
        C::TimelineTall => "native.tools.how.layers",
        C::ZoomSelection => "native.tools.how.zoomSelection",
        C::ZoomReset => "native.tools.how.fit",
        C::ZoomIn | C::ZoomOut => "native.tools.how.pinch",
        C::Copy | C::Duplicate | C::Delete | C::Mirror | C::ResetPose | C::ToggleMotionPaths => "native.tools.how.pill",
        C::Paste | C::PasteInPlace | C::SelectAll | C::SceneSettings => "native.tools.how.holdEmpty",
        C::SegmentValues | C::DisconnectSegment => "native.tools.how.holdJoint",
        C::SelectionMore => "native.tools.how.selectMore",
        C::CommandPalette => "native.tools.how.allTools",
        _ => return None,
    })
}

/// The most recent commands kept (today's `maxRecent`).
pub const MAX_RECENT: usize = 8;

#[cfg(feature = "engine")]
pub use page::*;

#[cfg(feature = "engine")]
mod page {
    use super::*;
    use crate::app::Core;
    use crate::commands::{Disabled, Effect};
    use crate::i18n::{Label, Msg};
    use crate::settings::SettingId;

    /// One command as a tile of All tools or a row of the palette.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Tile {
        pub id: CommandId,
        pub label: String,
        pub icon: Option<&'static str>,
        /// It runs now (a tap runs it); a disabled tile stays, greyed, with [`Tile::reason`].
        pub enabled: bool,
        /// Why it cannot run now (another workspace, nothing selected), in the interface's language; empty when it can.
        pub reason: String,
        /// How it is done on a phone besides the tile (a gesture, a place); empty when the tile is the way.
        pub how: String,
        /// A toggle's state; `None` for a command that is not a toggle.
        pub checked: Option<bool>,
        /// Ran lately (the palette's recent commands).
        pub recent: bool,
        /// The matched ranges of the label, for a search's highlight.
        pub ranges: Vec<[usize; 2]>,
    }

    /// A group of All tools: a registry category, or the commands a phone does not have.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Group {
        /// The category (`file`, `animation`, …), or `absent` for what is not on a phone.
        pub id: &'static str,
        pub title: String,
        pub tiles: Vec<Tile>,
    }

    /// What a search found besides commands.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Found {
        /// A command: run it with [`Core::run_tool`].
        Command(Tile),
        /// A row of Settings: open its section at it.
        Setting { key: &'static str, section: &'static str, label: String, section_title: String, ranges: Vec<[usize; 2]> },
        /// Go to this frame (from 1): the query was its number.
        Frame { frame: u32, label: String },
    }

    /// The All tools page: with no query every group; with one, the search's results best first (and no groups).
    #[derive(Clone, Debug, PartialEq)]
    pub struct Tools {
        pub groups: Vec<Group>,
        pub results: Vec<Found>,
    }

    impl Core {
        /// The recent commands, most recent first (the `recentCommands` setting; unknown ids are dropped).
        pub fn recent_commands(&self) -> Vec<CommandId> {
            let value = self.settings.value(SettingId::RecentCommands);
            value.as_arr().unwrap_or_default().iter().filter_map(|id| id.as_str().and_then(CommandId::from_id)).filter(|id| listed(*id)).collect()
        }

        /// All tools for `query` (see [`Tools`]). Every listed command is on the page: those a phone has under their
        /// category, the others in the last group with the reason.
        pub fn tools(&self, query: &str) -> Tools {
            let presentation = self.presentation();
            let states = self.command_states();
            let recent = self.recent_commands();
            let tile = |state: &crate::command_states::CommandState, ranges: Vec<[usize; 2]>| {
                let info = state.id.info();
                let absent = absent_on_phone(state.id);
                let reason = match (absent, state.availability.disabled) {
                    (Some(key), _) => presentation.text(&Msg::new(key)),
                    (None, Some(Disabled::NotAvailable)) => presentation.text(&Msg::new("native.notYet")),
                    (None, Some(Disabled::Mode(mode))) => presentation.text(&Msg::new(match mode {
                        crate::commands::Mode::Animate => "overlays.mode.animate",
                        crate::commands::Mode::Draw => "overlays.mode.draw",
                        crate::commands::Mode::Build => "overlays.mode.rig",
                    })),
                    (None, Some(Disabled::Requirement(requirement))) => presentation.text(&Msg::new(requirement.reason_key())),
                    (None, None) => String::new(),
                };
                Tile {
                    id: state.id,
                    label: state.label.clone(),
                    icon: info.icon,
                    enabled: absent.is_none() && state.availability.disabled.is_none(),
                    reason,
                    how: self.how(state.id),
                    checked: state.checked,
                    recent: recent.contains(&state.id),
                    ranges,
                }
            };
            let listed_states: Vec<&crate::command_states::CommandState> = states.iter().filter(|state| listed(state.id)).collect();
            let candidates: Vec<Candidate> = listed_states.iter().map(|state| Candidate { id: state.id, label: &state.label, enabled: absent_on_phone(state.id).is_none() && state.availability.disabled.is_none() }).collect();
            if query.trim().is_empty() {
                let mut groups: Vec<Group> = CATEGORIES.iter().map(|(id, key)| Group { id, title: presentation.label(&Label::key(key)), tiles: Vec::new() }).collect();
                let mut absent = Group { id: "absent", title: presentation.text(&Msg::new("native.tools.absent")), tiles: Vec::new() };
                for (index, _) in rank(&candidates, "", &[]) {
                    let state = listed_states[index];
                    let made = tile(state, Vec::new());
                    if absent_on_phone(state.id).is_some() {
                        absent.tiles.push(made);
                    } else if let Some(group) = groups.iter_mut().find(|group| group.id == state.id.info().category) {
                        group.tiles.push(made);
                    }
                }
                groups.retain(|group| !group.tiles.is_empty());
                if !absent.tiles.is_empty() {
                    groups.push(absent);
                }
                let mut recent_group: Vec<Tile> = recent.iter().filter_map(|id| listed_states.iter().find(|state| state.id == *id)).filter(|state| absent_on_phone(state.id).is_none()).map(|state| tile(state, Vec::new())).collect();
                if !recent_group.is_empty() {
                    recent_group.truncate(MAX_RECENT);
                    groups.insert(0, Group { id: "recent", title: presentation.text(&Msg::new("native.tools.recent")), tiles: recent_group });
                }
                return Tools { groups, results: Vec::new() };
            }
            let mut scored: Vec<(f64, Found)> = rank(&candidates, query, &recent)
                .into_iter()
                .map(|(index, found)| {
                    let found = found.unwrap_or(Match { score: 0.0, ranges: Vec::new() });
                    (found.score, Found::Command(tile(listed_states[index], found.ranges)))
                })
                .collect();
            for (row, found) in crate::settings::page::search(self.settings(), presentation, self.touch_active(), query) {
                // A setting ranks as a command without its recent bonus, below the commands it ties with.
                scored.push((found.score - 0.5, Found::Setting { key: row.id.key(), section: row.section, label: row.label, section_title: row.section_title, ranges: found.ranges }));
            }
            let total = self.timeline().model().total;
            if let Ok(frame) = query.trim().parse::<u32>() && frame >= 1 && frame <= total {
                let label = presentation.text(&Msg::new("native.tools.goToFrame").with("frame", f64::from(frame)));
                scored.push((f64::INFINITY, Found::Frame { frame, label }));
            }
            scored.sort_by(|(a, _), (b, _)| b.total_cmp(a));
            Tools { groups: Vec::new(), results: scored.into_iter().map(|(_, found)| found).collect() }
        }

        /// How a command is done on a phone besides its tile, following Settings › Gestures (with the taps off, Undo is
        /// only in the bar; with the double tap off, Fit is only its tile).
        fn how(&self, id: CommandId) -> String {
            let on = |setting| self.settings.value(setting).as_bool() != Some(false);
            let key = match how_on_phone(id) {
                Some("native.tools.how.undo" | "native.tools.how.redo") if !on(SettingId::GestureMultiTap) => Some("native.tools.how.bar"),
                Some("native.tools.how.zoomSelection" | "native.tools.how.fit") if !on(SettingId::GestureDoubleTapFit) => None,
                key => key,
            };
            key.map(|key| self.presentation().text(&Msg::new(key))).unwrap_or_default()
        }

        /// Runs a command from All tools or the palette, and remembers it among the recent commands (saved with Settings).
        pub fn run_tool(&mut self, id: CommandId) -> Vec<Effect> {
            let mut effects = Vec::new();
            if listed(id) {
                let mut words: Vec<styk_doc::Value> = vec![styk_doc::Value::str(id.id())];
                words.extend(self.recent_commands().into_iter().filter(|other| *other != id).map(|other| styk_doc::Value::str(other.id())));
                words.truncate(MAX_RECENT);
                let now = self.now;
                effects.extend(self.dispatch(crate::commands::Command::Settings(crate::settings::Event::Set { id: SettingId::RecentCommands, value: styk_doc::Value::array(words), now })));
            }
            effects.extend(self.dispatch(crate::commands::Command::Run(id)));
            effects
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Today's `tests/command-registry.test.mjs` cases.
    #[test]
    fn a_match_ignores_case_and_accents_and_reports_its_ranges() {
        assert_eq!(fuzzy_match("SAVE", "Save as…").unwrap().ranges, [[0, 4]]);
        assert_eq!(fuzzy_match("colour", "Reset colours").unwrap().ranges, [[6, 12]]);
        assert!(fuzzy_match("modifica", "Modificà").is_some());
        assert_eq!(fuzzy_match("xyz", "Undo"), None);
        assert_eq!(fuzzy_match("ud", "Send backward"), None, "scattered letters do not match");
        assert!(fuzzy_match("undo", "Undo").unwrap().score > fuzzy_match("undo", "Undo history").unwrap().score, "an exact label wins");
    }

    #[test]
    fn a_short_query_is_an_abbreviation_only_of_word_starts_and_runs() {
        assert_eq!(fuzzy_match("flip", "Make movieclip from frames fill layers"), None, "letters scattered over words");
        assert!(fuzzy_match("flip", "Flip view").is_some(), "a substring");
        assert!(fuzzy_match("fl", "Fit layers").is_some(), "word starts");
        assert!(fuzzy_match("mcf", "Make clip frames").is_some(), "word starts");
        assert!(fuzzy_match("mkclp", "Make clip").is_some(), "longer queries keep the looser abbreviation");
        assert_eq!(fuzzy_match("", "Anything").unwrap(), Match { score: 0.0, ranges: Vec::new() });
    }

    #[test]
    fn rows_rank_matches_first_keywords_lower_disabled_lower_and_recent_ones_early() {
        use CommandId as C;
        let candidates = [
            Candidate { id: C::MirrorVertical, label: "Flip vertically", enabled: true },
            Candidate { id: C::Mirror, label: "Flip horizontally", enabled: true },
            Candidate { id: C::SplitSegment, label: "Split", enabled: false },
            Candidate { id: C::Export, label: "Export", enabled: true },
            Candidate { id: C::Undo, label: "Undo", enabled: true },
        ];
        let first = |query: &str, recent: &[C]| rank(&candidates, query, recent).first().map(|(index, _)| candidates[*index].id);
        let flip = rank(&candidates, "flip vert", &[]);
        assert_eq!(candidates[flip[0].0].id, C::MirrorVertical);
        assert_eq!(flip[0].1.as_ref().unwrap().ranges, [[0, 4], [5, 9]]);
        assert_eq!(first("fh", &[]), Some(C::Mirror), "word-start abbreviations match");
        assert_eq!(first("mirror", &[]), Some(C::Mirror), "a keyword finds a renamed command, and a runnable one ranks first");
        let split = rank(&candidates, "split", &[]);
        assert_eq!(split.len(), 1, "a command that cannot run now stays findable");
        assert_eq!(first("", &[C::Export]), Some(C::Export), "recent commands lead the empty query");
        assert_eq!(first("", &[]), Some(C::Undo), "then the categories in today's order: Edit before Figure and Export");
    }

    #[test]
    fn a_phone_says_why_it_lacks_a_command_and_how_it_does_the_others() {
        assert_eq!(absent_on_phone(CommandId::Minimize), Some("native.tools.absent.window"));
        assert_eq!(absent_on_phone(CommandId::CheckUpdates), Some("native.tools.absent.store"));
        assert_eq!(absent_on_phone(CommandId::FocusNextRegion), Some("native.tools.absent.keyboard"));
        assert_eq!(absent_on_phone(CommandId::Undo), None);
        assert_eq!(how_on_phone(CommandId::Undo), Some("native.tools.how.undo"));
        assert!(CATEGORIES.iter().all(|(id, _)| CommandId::ALL.iter().any(|command| command.info().category == *id)), "every category has commands");
    }
}
