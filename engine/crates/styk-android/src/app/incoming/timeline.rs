//! Timeline input. Android controls its own viewport; the session still owns selection, history and all edits.

use styk_core::commands::{Command, CommandId};
use styk_core::settings::TimelineMode;
use styk_core::timeline::{Card, Edit, Event, Identity, Modifiers, Payload, RowKind};

use super::{unknown, Turn};
use crate::app::state::Window;
use crate::wire::Read;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    document: u64,
    lineage: u64,
    revision: u64,
}

impl Stamp {
    fn read(read: &mut Read) -> Result<Self, String> {
        Ok(Self { document: read.u64("document")?, lineage: read.u64("lineage")?, revision: read.u64("revision")? })
    }

    fn matches(self, id: Option<Identity>) -> bool {
        id.is_some_and(|id| self.document == id.document.get() && self.lineage == id.lineage && self.revision == id.revision)
    }

    // The old rows can stay on screen during an asynchronous projection rebuild. They are safe to draw, not to edit.
    fn current(self, turn: &Turn) -> bool {
        let core = &turn.host.core;
        let timeline = core.timeline();
        self.matches(timeline.model().identity)
            && timeline.projection_current()
            && core.documents.active().is_some_and(|doc| {
                self.document == doc.id().get() && self.lineage == doc.lineage() && self.revision == doc.revision()
            })
    }
}

fn action(id: CommandId, payload: Payload, now: u64) -> Event {
    Event::Action { id, payload, now }
}

fn card_event(card: &Card, count: usize, mode: TimelineMode, op: u8, frames: u32, now: u64) -> Option<Event> {
    let index = card.index;
    if index >= count || card.end <= card.tick {
        return None;
    }
    Some(match op {
        0 if mode == TimelineMode::Simple => action(CommandId::TimelineSelectCard, Payload::Card { index, modifiers: Modifiers::default() }, now),
        // The overview shows scene cards also in Advanced. Seeking here must not change the selected layers.
        0 => action(CommandId::TimelineSeek, Payload::Number(f64::from(card.tick)), now),
        1 if (1..=65535).contains(&frames) && frames != card.end - card.tick => Event::Edit(Edit::Hold { index, frames }),
        2 => Event::Edit(Edit::DuplicateCard { index }),
        3 if count > 1 => Event::Edit(Edit::DeleteCard { index }),
        _ => return None,
    })
}

fn preview_range(start: u32, end: u32, total: u32) -> Option<Payload> {
    if start >= end || end > total {
        return None;
    }
    Some(if start == 0 && end == total {
        Payload::EntireRange
    } else {
        // Registry inputs are one-based and inclusive; Android uses half-open tick intervals.
        Payload::Range { first: f64::from(start) + 1., last: f64::from(end) }
    })
}

fn layer_event(id: String, kind: Option<RowKind>, op: u8, value: i32, name: &str, now: u64) -> Option<Event> {
    use RowKind::*;
    let user = kind == Some(Layer);
    let folder = kind == Some(Folder);
    let fixed = matches!(kind, Some(Scene | Camera));
    let global = id.is_empty() && kind.is_none();
    let flag = matches!(value, 0 | 1);
    let edit = match op {
        0 if (user || fixed) && (0..=2).contains(&value) => {
            let modifiers = Modifiers { toggle: value == 1, extend: value == 2 };
            return Some(action(CommandId::TimelineSelectLayer, Payload::Layer { id, modifiers }, now));
        }
        1 if (user || fixed) && flag => Edit::Visible { id, visible: value == 1 },
        2 if (user || fixed) && flag => Edit::Locked { id, locked: value == 1 },
        3 if global && flag => Edit::NewLayer { drawing: value == 1 },
        4 if user || folder => Edit::DeleteLayer { id },
        5 if (user || folder) && !name.trim().is_empty() => Edit::RenameLayer { id, name: name.trim().to_owned() },
        6 if user && matches!(value, -1 | 1) => Edit::Step { id, by: i64::from(value) },
        7 if user => Edit::DuplicateLayer { id },
        8 if global => Edit::NewFolder,
        9 if folder => Edit::Collapse { id },
        10 if user && (-1..6).contains(&value) => Edit::Color { id, color: usize::try_from(value).ok() },
        11 if user && value >= 2 => Edit::Reorder { id, to: value as usize },
        12 if global => Edit::ShowAllLayers,
        13 if global => Edit::UnlockAllLayers,
        _ => return None,
    };
    Some(Event::Edit(edit))
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "TimelineWindow" => {
            turn.state.window = Window {
                first_row: read.u32("first_row")?,
                rows: read.u32("rows")?.clamp(1, 4096),
                first_frame: read.u32("first_frame")?,
                frames: read.u32("frames")?.clamp(1, 100_000),
            };
        }
        "TimelineRows" => {
            turn.state.window.first_row = read.u32("first_row")?;
            turn.state.window.rows = read.u32("rows")?.clamp(1, 4096);
        }
        "TimelineFrames" => {
            turn.state.window.first_frame = read.u32("first_frame")?;
            turn.state.window.frames = read.u32("frames")?.clamp(1, 100_000);
        }
        "TimelineCardAction" => {
            let stamp = Stamp::read(read)?;
            let index = read.u32("index")? as usize;
            let tick = read.u32("tick")?;
            let end = read.u32("end")?;
            let op = read.u8("action")?;
            let frames = read.u32("frames")?;
            let gate = match op {
                0 => CommandId::TimelineSeek,
                1 => CommandId::ExtendKeyframe,
                2 => CommandId::AddFrame,
                3 => CommandId::DeleteFrame,
                4 => CommandId::TimelineSelectCard,
                _ => return Ok(()),
            };
            if !stamp.current(turn) || gate.info().availability(&turn.host.core.command_gates(), true).disabled.is_some() {
                return Ok(());
            }
            let now = turn.host.now();
            let panel = turn.host.core.timeline();
            let model = panel.model();
            let card = Card { index, tick, end };
            if panel.cards_in(tick, tick.saturating_add(1)).first() != Some(&card) {
                return Ok(());
            }
            if op == 4 {
                let last = frames as usize;
                if model.mode != TimelineMode::Simple || last >= model.card_count {
                    return Ok(());
                }
                // Establish the exact anchor first. A stale desktop anchor must not select unrelated cards.
                for (index, extend) in [(index, false), (last, true)] {
                    let modifiers = Modifiers { toggle: false, extend };
                    turn.host.send(Command::Timeline(action(CommandId::TimelineSelectCard, Payload::Card { index, modifiers }, now)));
                }
            } else if let Some(event) = card_event(&card, model.card_count, model.mode, op, frames, now) {
                turn.host.send(Command::Timeline(event));
            }
        }
        "TimelinePlaybackRange" => {
            let stamp = Stamp::read(read)?;
            let start = read.u32("start")?;
            let end = read.u32("end")?;
            let id = CommandId::TimelinePlaybackRange;
            if !stamp.current(turn) || id.info().availability(&turn.host.core.command_gates(), true).disabled.is_some() {
                return Ok(());
            }
            let now = turn.host.now();
            if let Some(range) = preview_range(start, end, turn.host.core.timeline().model().total) {
                turn.host.send(Command::Timeline(action(id, range, now)));
            }
        }
        "TimelineLayerAction" => {
            let stamp = Stamp::read(read)?;
            let id = read.str("id")?.to_owned();
            let op = read.u8("action")?;
            let value = read.i32("value")?;
            let name = read.str("name")?;
            if !stamp.current(turn) {
                return Ok(());
            }
            let now = turn.host.now();
            let panel = turn.host.core.timeline();
            let kind = if id.is_empty() {
                None
            } else {
                panel.rows_in(0, panel.model().row_count).find(|(row, _)| row.id == id).map(|(row, _)| row.kind)
            };
            if let Some(event) = layer_event(id, kind, op, value, name, now) {
                turn.host.send(Command::Timeline(event));
            }
        }
        "TimelineCellAction" => {
            let stamp = Stamp::read(read)?;
            let id = read.str("id")?.to_owned();
            let tick = read.u32("tick")?;
            let through = read.u32("through")?;
            let op = read.u8("action")?;
            let value = read.i32("value")?;
            if !stamp.current(turn) || CommandId::TimelineSelectCell.info().availability(&turn.host.core.command_gates(), true).disabled.is_some() {
                return Ok(());
            }
            let now = turn.host.now();
            let panel = turn.host.core.timeline();
            let model = panel.model();
            if model.mode != TimelineMode::Advanced || tick >= model.total {
                return Ok(());
            }
            let Some((layer, _)) = panel.rows_in(0, model.row_count).find(|(row, _)| row.id == id && !row.folder) else {
                return Ok(());
            };
            let event = if op <= 1 {
                let modifiers = Modifiers { extend: op == 1, toggle: false };
                action(CommandId::TimelineSelectCell, Payload::CellAt { id, tick, modifiers }, now)
            } else {
                if layer.locked || model.selected_layers.len() != 1 || model.selected_layers[0] != id {
                    return Ok(());
                }
                let selected = model.selected.first() == Some(tick as usize) && model.selected.last() == Some(through as usize);
                let edit = match op {
                    2 if (1..=65535).contains(&value) && layer.exposures.binary_search_by_key(&tick, |cell| cell.tick).is_ok() => {
                        Edit::Resize { id, tick, frames: value as u32 }
                    }
                    3 | 4 if selected && valid_move(tick, through, value) => Edit::MoveKeys { by: i64::from(value), copy: op == 4 },
                    5 if selected && (0..6).contains(&value) => {
                        use styk_core::timeline::easing::{Easing, Mode};
                        let mode = Mode::ALL[value as usize];
                        if layer.drawing && mode != Mode::Constant {
                            return Ok(());
                        }
                        Edit::Easing(Easing { mode, ..Easing::default() })
                    }
                    _ => return Ok(()),
                };
                Event::Edit(edit)
            };
            turn.host.send(Command::Timeline(event));
        }
        other => return Err(unknown("timeline", other)),
    }
    Ok(())
}

fn valid_move(tick: u32, through: u32, by: i32) -> bool {
    by != 0 && tick <= through && i64::from(tick) + i64::from(by) >= 0 && i64::from(through) + i64::from(by) < 10_000_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_core::identity::DocumentId;

    #[test]
    fn ignore_a_late_gesture_after_switch_reload_or_edit() {
        let stamp = Stamp { document: 100, lineage: 2, revision: 3 };
        let id = Identity { document: DocumentId::preview(100), lineage: 2, revision: 3 };
        assert!(stamp.matches(Some(id)));
        assert!(!stamp.matches(None));
        assert!(!stamp.matches(Some(Identity { document: DocumentId::preview(101), ..id })));
        assert!(!stamp.matches(Some(Identity { lineage: 3, ..id })));
        assert!(!stamp.matches(Some(Identity { revision: 4, ..id })));
    }

    #[test]
    fn holds_are_bounded_and_deleting_the_last_pose_is_not_an_option() {
        let card = Card { index: 0, tick: 7, end: 9 };
        let event = |op, frames| card_event(&card, 1, TimelineMode::Simple, op, frames, 5);
        assert!(matches!(event(0, 0), Some(Event::Action { id: CommandId::TimelineSelectCard, .. })));
        assert_eq!(event(1, 1), Some(Event::Edit(Edit::Hold { index: 0, frames: 1 })));
        assert_eq!(event(1, 65535), Some(Event::Edit(Edit::Hold { index: 0, frames: 65535 })));
        for frames in [0, 2, 65536, u32::MAX] {
            assert_eq!(event(1, frames), None);
        }
        assert_eq!(event(2, 0), Some(Event::Edit(Edit::DuplicateCard { index: 0 })));
        assert_eq!(event(3, 0), None);
        assert_eq!(card_event(&card, 2, TimelineMode::Advanced, 3, 0, 5), Some(Event::Edit(Edit::DeleteCard { index: 0 })));
        assert_eq!(card_event(&card, 2, TimelineMode::Advanced, 0, 0, 5), Some(action(CommandId::TimelineSeek, Payload::Number(7.), 5)));
    }

    #[test]
    fn preview_bounds_are_one_based_in_the_registry_and_reset_to_an_unrestricted_span() {
        assert_eq!(preview_range(0, 0, 0), None);
        assert_eq!(preview_range(2, 2, 8), None);
        assert_eq!(preview_range(5, 2, 8), None);
        assert_eq!(preview_range(3, 9, 8), None);
        assert_eq!(preview_range(0, 8, 8), Some(Payload::EntireRange));
        assert_eq!(preview_range(3, 4, 8), Some(Payload::Range { first: 4., last: 4. }));
        assert_eq!(preview_range(3, 8, 8), Some(Payload::Range { first: 4., last: 8. }));
    }

    #[test]
    fn moves_do_not_underflow_or_overflow_the_sheet() {
        assert!(valid_move(2, 4, -2));
        assert!(valid_move(5, 6, 1));
        assert!(!valid_move(2, 4, -3));
        assert!(!valid_move(2, 4, 0));
        assert!(!valid_move(1, 0, 1));
        assert!(!valid_move(1, 9_999_999, 1));
        assert!(!valid_move(0, 1, i32::MIN));
        assert!(!valid_move(0, 1, i32::MAX));
    }

    #[test]
    fn layer_changes_target_only_appropriate_rows() {
        use RowKind::*;
        let send = |kind, op, value| layer_event("x".into(), kind, op, value, " name ", 4);
        for kind in [None, Some(Camera), Some(Scene)] {
            for op in [4, 5, 6, 7, 9, 10, 11] {
                assert!(send(kind, op, 1).is_none());
            }
        }
        assert!(send(Some(Folder), 0, 0).is_none());
        assert_eq!(send(Some(Folder), 9, 0), Some(Event::Edit(Edit::Collapse { id: "x".into() })));
        assert_eq!(send(Some(Layer), 5, 0), Some(Event::Edit(Edit::RenameLayer { id: "x".into(), name: "name".into() })));
        assert_eq!(send(Some(Layer), 10, -1), Some(Event::Edit(Edit::Color { id: "x".into(), color: None })));
        assert!(send(Some(Layer), 10, 6).is_none());
        assert!(send(Some(Layer), 11, 0).is_none());
        assert_eq!(layer_event(String::new(), None, 3, 1, "", 4), Some(Event::Edit(Edit::NewLayer { drawing: true })));
    }
}
