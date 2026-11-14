//! The gestures of a block layer: painting (Place, Break, Box) and moving a selected rectangle (docs/engine/blocks.md, "Editing").
//!
//! A gesture keeps a draft in the session: the world on show with the gesture so far. Each update changes the draft alone (a
//! paint step walks the new points to cells with the grid's own path walk and touches only the chunks it crosses; a box or a move is
//! made again over the world it started from), so nothing is stored, published or patched while the pointer moves: the stage draws
//! the draft in place of the world on show ([`crate::ShownScene::block_world`]). The commit lands the gesture's whole edit as one
//! history entry ([`Editor::land`]); a cancel drops the draft.

use std::sync::Arc;

use styk_blocks::{CellRect, Edit, Flip, Move, Overlay, World};
use styk_doc::{Obj, Value};

use super::landing::{grid_error, Target};
use crate::{EditError, Editor};

/// What a paint gesture does along its points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    /// The block on every cell the pointer passes over.
    Place,
    /// Empty cells where the pointer passes.
    Break,
    /// The block on every cell of the rectangle between two corners.
    Box,
}

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Paint { tool: Tool, value: u16, last: Option<(f64, f64)>, rect: Option<CellRect> },
    Move { from: CellRect, dx: i32, dy: i32, copy: bool, whole: bool, flip: Flip },
}

/// A block gesture in progress.
#[derive(Clone, Debug)]
pub(crate) struct Gesture {
    pub kind: Kind,
    pub target: Target,
    /// Whether Auto key was on when it began: where it lands is decided by that.
    pub auto_key: bool,
    /// The world on show with the gesture so far: what the stage draws.
    pub draft: Arc<World>,
    /// From the world on show to the draft.
    pub edit: Edit,
    /// A block the palette lacks that the gesture places: the value the draft gives it and its record, added by the commit.
    pub definition: Option<(u16, Value)>,
}

/// A world the stage draws in place of the one the document stores while a block gesture is open: the draft of the world on show.
#[derive(Clone, Debug)]
pub struct BlockOverlay {
    /// The world the draft stands for.
    pub world: Arc<str>,
    pub cells: Arc<World>,
}

/// `[x, y]` or `{x, y}`: a point in the scene units of a block layer's grid.
pub(crate) fn point(value: &Value) -> Option<(f64, f64)> {
    let (x, y) = match value {
        Value::Obj(_) => (value.get("x")?.as_f64()?, value.get("y")?.as_f64()?),
        _ => (value.item(0)?.as_f64()?, value.item(1)?.as_f64()?),
    };
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

fn invalid() -> EditError {
    EditError::Invalid("errors.blocks.invalidBlockEdit".into())
}

/// The rectangle of cells `args` names: `cells: {x0, y0, x1, y1}` (cells, corners included, in either order) or `corners: [a, b]`
/// (two points of the layer; the cells under them are opposite corners).
pub(crate) fn cell_rect(args: &Value, grid: &styk_blocks::Grid) -> Result<CellRect, EditError> {
    if let Some(cells) = args.get("cells").filter(|cells| cells.is_object()) {
        let whole = |key: &str| cells.get(key).and_then(Value::as_f64).filter(|v| v.fract() == 0.0 && v.abs() <= i32::MAX as f64).map(|v| v as i32);
        let (Some(x0), Some(y0), Some(x1), Some(y1)) = (whole("x0"), whole("y0"), whole("x1"), whole("y1")) else { return Err(invalid()) };
        let rect = CellRect::from_corners(styk_blocks::Cell::new(x0, y0), styk_blocks::Cell::new(x1, y1));
        return if rect.in_range() { Ok(rect) } else { Err(EditError::Invalid("errors.blocks.outsideTheWorld".into())) };
    }
    let corners = args.get("corners").ok_or_else(invalid)?;
    let (Some(a), Some(b)) = (corners.item(0).as_ref().and_then(point), corners.item(1).as_ref().and_then(point)) else { return Err(invalid()) };
    let (Some(a), Some(b)) = (grid.cell_at(a.0, a.1), grid.cell_at(b.0, b.1)) else { return Err(EditError::Invalid("errors.blocks.outsideTheWorld".into())) };
    let rect = CellRect::from_corners(a, b);
    if rect.in_range() { Ok(rect) } else { Err(EditError::Invalid("errors.blocks.outsideTheWorld".into())) }
}

/// `{x0, y0, x1, y1}` of a rectangle of cells.
pub(crate) fn rect_value(rect: CellRect) -> Value {
    let mut out = Obj::new();
    for (key, value) in [("x0", rect.x0), ("y0", rect.y0), ("x1", rect.x1), ("y1", rect.y1)] {
        out.set(key, Value::Num(value as f64));
    }
    Value::object(out)
}

/// Whole cells for an offset of `d` scene units on a grid of `cell` units, rounded to the nearest (half away from zero).
fn whole_cells(d: f64, cell: i32) -> Option<i32> {
    let cells = (d / cell as f64).round();
    (cells.is_finite() && cells.abs() <= (2 * styk_blocks::CHUNK_LIMIT * styk_blocks::CHUNK_SIZE) as f64).then_some(cells as i32)
}

impl Gesture {
    fn new(kind: Kind, target: Target, auto_key: bool, definition: Option<(u16, Value)>) -> Gesture {
        let draft = Arc::new(target.base.clone());
        Gesture { kind, target, auto_key, draft, edit: Edit::default(), definition }
    }

    /// The draft made again over the world the gesture started from by `make` (a box, a move): the draft and its edit replaced.
    fn remake(&mut self, make: impl FnOnce(&mut World) -> Result<Edit, styk_blocks::Error>) -> Result<bool, EditError> {
        let mut draft = self.target.base.clone();
        let edit = make(&mut draft).map_err(grid_error)?;
        let changed = !(edit.is_empty() && self.edit.is_empty());
        self.draft = Arc::new(draft);
        self.edit = edit;
        Ok(changed)
    }

    /// The move's rectangle where it lands now.
    fn landed(&self) -> Option<CellRect> {
        let Kind::Move { from, dx, dy, .. } = &self.kind else { return None };
        Some(CellRect { x0: from.x0 + dx, y0: from.y0 + dy, x1: from.x1 + dx, y1: from.y1 + dy })
    }

    fn redo_move(&mut self) -> Result<bool, EditError> {
        let Kind::Move { from, dx, dy, copy, whole, flip } = self.kind.clone() else { return Ok(false) };
        if dx == 0 && dy == 0 && !flip.x && !flip.y {
            return self.remake(|_| Ok(Edit::default()));
        }
        let overlay = if whole { Overlay::Whole } else { Overlay::Blocks };
        self.remake(|draft| draft.move_rect(Move { from, dx, dy, copy, overlay, flip }))
    }
}

impl Editor {
    /// The value a cell takes for `block` (`null` or 0: empty; a number: that palette value; a block record: its place in the palette,
    /// or the place the commit will give it when the palette lacks it, with its record to add).
    pub(crate) fn block_value(&self, block: &Value) -> Result<(u16, Option<(u16, Value)>), EditError> {
        let palette = self.report.path(&["_styk", "blockPalette"]).and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default();
        match block {
            Value::Null => Ok((0, None)),
            Value::Num(n) if n.fract() == 0.0 && *n >= 0.0 && *n <= palette.len() as f64 => Ok((*n as u16, None)),
            Value::Num(_) => Err(EditError::Invalid("errors.blocks.blockNotInPalette".into())),
            Value::Obj(_) => {
                let id = block.get("id").and_then(Value::as_str).ok_or_else(|| EditError::Invalid("errors.blocks.invalidBlock".into()))?;
                if let Some(at) = palette.iter().position(|entry| entry.get("id").and_then(Value::as_str) == Some(id)) {
                    return Ok(((at + 1) as u16, None));
                }
                if palette.len() >= crate::load::MAX_BLOCK_PALETTE {
                    return Err(EditError::Invalid("errors.blocks.thePaletteIsFull".into()));
                }
                let record = super::palette::stored_block(block)?;
                let value = (palette.len() + 1) as u16;
                Ok((value, Some((value, record))))
            }
            _ => Err(EditError::Invalid("errors.blocks.invalidBlock".into())),
        }
    }

    /// Lands a block gesture still open when another begins (its pointer went up without a commit), before the new one reads the
    /// world it starts from.
    fn land_open_block_gesture(&mut self) -> Result<(), EditError> {
        if self.block_gesture.is_some() {
            self.end_block_gesture(true)?;
        }
        Ok(())
    }

    /// Ends the block gesture in progress: lands it (`commit`) or drops it. Whether it changed the document.
    pub(crate) fn end_block_gesture(&mut self, commit: bool) -> Result<bool, EditError> {
        let Some(gesture) = self.block_gesture.take() else { return Ok(false) };
        if !commit {
            return Ok(false);
        }
        let label = match &gesture.kind {
            Kind::Paint { tool: Tool::Place, .. } => "Place blocks",
            Kind::Paint { tool: Tool::Break, .. } => "Break blocks",
            Kind::Paint { tool: Tool::Box, value: 0, .. } => "Clear box of blocks",
            Kind::Paint { tool: Tool::Box, .. } => "Box of blocks",
            Kind::Move { copy: true, .. } => "Copy blocks",
            Kind::Move { .. } => "Move blocks",
        };
        let definitions: Vec<(u16, Value)> = gesture.definition.into_iter().collect();
        self.land(label, &gesture.target, gesture.auto_key, &gesture.edit, &definitions)
    }

    /// `beginBlockPaint({layer, tick, tool, block})`: a paint gesture on block layer `layer` (the active one) at `tick` (the playhead):
    /// `tool` `place` (the default), `break` or `box`; `block` the block placed (a palette value, or a block's record: one the palette
    /// lacks is added by the commit). Nothing changes until the first update.
    pub(crate) fn begin_block_paint(&mut self, args: &Value) -> Result<bool, EditError> {
        let tool = match args.get("tool").and_then(Value::as_str) {
            None | Some("place") => Tool::Place,
            Some("break") => Tool::Break,
            Some("box") => Tool::Box,
            Some(_) => return Err(invalid()),
        };
        let (value, definition) = if tool == Tool::Break { (0, None) } else { self.block_value(args.get("block").unwrap_or(&Value::Null))? };
        if tool == Tool::Place && value == 0 {
            return Err(EditError::Invalid("errors.blocks.chooseABlockToPlace".into()));
        }
        self.land_open_block_gesture()?;
        let target = self.block_target(args.get("layer").unwrap_or(&Value::Null), args.get("tick").unwrap_or(&Value::Null), self.auto_key)?;
        // A block the palette lacks takes the place after the palette as it is now (a gesture landed just now may have added one).
        let (value, definition) = match definition {
            Some(_) => self.block_value(args.get("block").unwrap_or(&Value::Null))?,
            None => (value, None),
        };
        let auto_key = self.auto_key;
        self.block_gesture = Some(Gesture::new(Kind::Paint { tool, value, last: None, rect: None }, target, auto_key, definition));
        Ok(true)
    }

    /// `updateBlockPaint({points} | {corners})`: Place and Break take the points the pointer passed since the last update (scene units
    /// of the layer's grid), joined to the last one; Box takes its two corners. Only the draft changes. Whether it did.
    pub(crate) fn update_block_paint(&mut self, args: &Value) -> Result<bool, EditError> {
        let Some(gesture) = self.block_gesture.as_mut() else { return Ok(false) };
        let Kind::Paint { tool, value, last, rect } = &mut gesture.kind else { return Ok(false) };
        let (tool, value) = (*tool, *value);
        if tool == Tool::Box {
            let corners = cell_rect(args, &gesture.target.grid)?;
            if *rect == Some(corners) {
                return Ok(false);
            }
            // The corners are the box's once the grid took them: a refused box leaves the gesture as it was.
            let changed = gesture.remake(|draft| draft.fill_rect(corners, value))?;
            if let Kind::Paint { rect, .. } = &mut gesture.kind {
                *rect = Some(corners);
            }
            return Ok(changed);
        }
        let given: Vec<(f64, f64)> = match args.get("points").and_then(|points| points.elements().map(|items| items.iter().collect::<Vec<_>>())) {
            Some(items) => items.iter().map(point).collect::<Option<_>>().ok_or_else(invalid)?,
            None => return Err(invalid()),
        };
        if given.is_empty() {
            return Ok(false);
        }
        let mut path = Vec::with_capacity(given.len() + 1);
        path.extend(*last);
        path.extend_from_slice(&given);
        let step = Arc::make_mut(&mut gesture.draft).paint_path(&gesture.target.grid, &path, value).map_err(grid_error)?;
        *last = given.last().copied();
        let changed = !step.is_empty();
        gesture.edit.merge(step);
        Ok(changed)
    }

    /// `commitBlockPaint()`: the paint gesture lands as one history entry. Whether it changed the document.
    pub(crate) fn commit_block_paint(&mut self) -> Result<bool, EditError> {
        if !matches!(self.block_gesture.as_ref().map(|gesture| &gesture.kind), Some(Kind::Paint { .. })) {
            return Ok(false);
        }
        self.end_block_gesture(true)
    }

    /// `cancelBlockPaint()`: the paint gesture's draft is dropped. Whether one was open.
    pub(crate) fn cancel_block_paint(&mut self) -> bool {
        if !matches!(self.block_gesture.as_ref().map(|gesture| &gesture.kind), Some(Kind::Paint { .. })) {
            return false;
        }
        self.block_gesture = None;
        true
    }

    /// `beginBlockMove({layer, tick, cells | corners, copy, whole, flip: {x, y}})`: a gesture that moves the selected rectangle of cells
    /// (`copy`: leaves the source; `whole`: its empty cells clear what they land on; `flip`: mirrored as it lands). Answers the rectangle.
    pub(crate) fn begin_block_move(&mut self, args: &Value) -> Result<Value, EditError> {
        self.land_open_block_gesture()?;
        let target = self.block_target(args.get("layer").unwrap_or(&Value::Null), args.get("tick").unwrap_or(&Value::Null), self.auto_key)?;
        let from = cell_rect(args, &target.grid)?;
        let flag = |key: &str| args.get(key).is_some_and(Value::truthy);
        let flip = Flip { x: args.path(&["flip", "x"]).is_some_and(Value::truthy), y: args.path(&["flip", "y"]).is_some_and(Value::truthy) };
        let auto_key = self.auto_key;
        let mut gesture = Gesture::new(Kind::Move { from, dx: 0, dy: 0, copy: flag("copy"), whole: flag("whole"), flip }, target, auto_key, None);
        gesture.redo_move()?;
        self.block_gesture = Some(gesture);
        Ok(rect_value(from))
    }

    /// `updateBlockMove({dx, dy, copy, whole, flip})`: the rectangle moved by `dx`, `dy` scene units from where it began, in whole cells;
    /// `copy`, `whole` and `flip` change when given. Only the draft changes. Answers the rectangle where it lands.
    pub(crate) fn update_block_move(&mut self, args: &Value) -> Result<Value, EditError> {
        let Some(gesture) = self.block_gesture.as_mut() else { return Ok(Value::Null) };
        let cell = gesture.target.grid.cell_size();
        let Kind::Move { from, dx, dy, copy, whole, flip } = gesture.kind.clone() else { return Ok(Value::Null) };
        let offset = |key: &str, current: i32| -> Result<i32, EditError> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(current),
                Some(value) => value.as_f64().and_then(|d| whole_cells(d, cell)).ok_or_else(invalid),
            }
        };
        let (dx, dy) = (offset("dx", dx)?, offset("dy", dy)?);
        let copy = args.get("copy").map_or(copy, Value::truthy);
        let whole = args.get("whole").map_or(whole, Value::truthy);
        let flip = args.get("flip").filter(|flip| flip.is_object()).map_or(flip, |value| Flip { x: value.get("x").is_some_and(Value::truthy), y: value.get("y").is_some_and(Value::truthy) });
        let previous = std::mem::replace(&mut gesture.kind, Kind::Move { from, dx, dy, copy, whole, flip });
        if let Err(error) = gesture.redo_move() {
            gesture.kind = previous;
            return Err(error);
        }
        Ok(gesture.landed().map_or(Value::Null, rect_value))
    }

    /// `commitBlockMove()`: the move lands as one history entry. Whether it changed the document.
    pub(crate) fn commit_block_move(&mut self) -> Result<bool, EditError> {
        if !matches!(self.block_gesture.as_ref().map(|gesture| &gesture.kind), Some(Kind::Move { .. })) {
            return Ok(false);
        }
        self.end_block_gesture(true)
    }

    /// `cancelBlockMove()`: the move's draft is dropped. Whether one was open.
    pub(crate) fn cancel_block_move(&mut self) -> bool {
        if !matches!(self.block_gesture.as_ref().map(|gesture| &gesture.kind), Some(Kind::Move { .. })) {
            return false;
        }
        self.block_gesture = None;
        true
    }

    /// The world the stage draws in place of the stored one while a block gesture is open, if it shows one.
    pub(crate) fn block_overlay(&self) -> Option<BlockOverlay> {
        let gesture = self.block_gesture.as_ref()?;
        Some(BlockOverlay { world: gesture.target.shown.clone()?, cells: gesture.draft.clone() })
    }

    /// What the interface is told of the block gesture in progress (`null` between gestures): `{kind: 'paint' | 'move', layer, tick,
    /// world, tool, rect}` (`world` the world on show it is drawn over; `rect` a box's or a move's rectangle where it lands).
    pub(crate) fn block_gesture_view(&self) -> Value {
        let Some(gesture) = self.block_gesture.as_ref() else { return Value::Null };
        let mut out = Obj::new();
        let (kind, tool, rect) = match &gesture.kind {
            Kind::Paint { tool, rect, .. } => ("paint", Some(match tool { Tool::Place => "place", Tool::Break => "break", Tool::Box => "box" }), *rect),
            Kind::Move { .. } => ("move", None, gesture.landed()),
        };
        out.set("kind", Value::str(kind));
        out.set("layer", Value::str(&gesture.target.layer));
        out.set("tick", Value::Num(gesture.target.tick));
        out.set("world", gesture.target.shown.as_deref().map_or(Value::Null, Value::str));
        if let Some(tool) = tool {
            out.set("tool", Value::str(tool));
        }
        out.set("rect", rect.map_or(Value::Null, rect_value));
        Value::object(out)
    }
}
