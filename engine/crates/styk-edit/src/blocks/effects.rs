//! Breaking and placing blocks as effects (docs/BLOCKS.md "Breaking, placing and drops"): `addBlockEffect` makes the Break or
//! Place clips of a block layer and the key where their blocks change, as one history step.
//!
//! A clip names a rectangle of cells and lies under its layer from the tick asked for. The world changes at `tick + length`, as
//! an edit with Auto key on lands there ([`Editor::land`]: a key made there, a copy of the one on show, the edit carried into the
//! later keys), so the effect (`styk_eval::vfx::blocks`) finds that key as its moment: the cracks fill the `length` frames before
//! it, the pieces and the drop the frames after. The clips' other edits are the effects timeline's own; none moves the key.

use styk_blocks::{CellRect, Edit};
use styk_doc::{Obj, Value};
use styk_eval::vfx::blocks::{CRACKS_ID, DROP_TIME, PIECE_LIFE, PUFF_LIFE};

use super::landing::grid_error;
use crate::{EditError, Editor};

/// Frames the anticipation of a Break or Place (the cracks, the growing block) may last.
pub const MAX_LENGTH: f64 = 600.0;
/// A clip's rectangle is at most this many cells wide and high.
pub const MAX_SIDE: u64 = 8;

fn invalid() -> EditError {
    EditError::Invalid("errors.blocks.invalidBlockEdit".into())
}

/// What kind of effect a call makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Break,
    Place,
}

impl Editor {
    /// `addBlockEffect({layer, kind, tick, length, cells, block, cracks, drop, collector, pieces, puff})`: for each rectangle of
    /// `cells` (`{x0, y0, x1, y1}`, corners included, or a list of them; at most 8 by 8 cells each) a clip of the block layer `layer`
    /// (the active layer when not given) from `tick` (the playhead when not given), and the edit that empties the cells (`kind`
    /// `break`, the default) or puts `block` in them (`place`; a palette value or a block's record, added when the palette lacks
    /// it) landed at `tick + length` as an edit with Auto key on lands. `cracks` is the cracks' palette entry (id `effect/cracks`),
    /// added with a Break when the palette lacks it. A Break clip lasts `length` (12 when not given) and the pieces' 14 frames, and
    /// 36 more with a drop (`drop`, on when not given; `collector` the unique id of the figure that collects it); a Place clip
    /// `length` (3) and 8 frames. One history step; answers the clips' identities.
    pub(crate) fn add_block_effect(&mut self, args: &Value) -> Result<Value, EditError> {
        let arg = |key: &str| args.get(key).unwrap_or(&Value::Null);
        let kind = match arg("kind").as_str() {
            None | Some("break") => Kind::Break,
            Some("place") => Kind::Place,
            Some(_) => return Err(invalid()),
        };
        let length = match arg("length") {
            Value::Null => if kind == Kind::Break { 12.0 } else { 3.0 },
            Value::Num(n) if n.fract() == 0.0 && (1.0..=MAX_LENGTH).contains(n) => *n,
            _ => return Err(crate::invalid_with("errors.blocks.effectLengthOutOfRange", vec![("max", Value::Num(MAX_LENGTH))])),
        };
        let start = self.tick_or_playhead(arg("tick"));
        if !start.is_finite() || start < 0.0 || start.fract() != 0.0 || start + length > crate::sheet::MAX_SHEET_TICKS {
            return Err(invalid());
        }
        let flag = |key: &str, default: bool| match arg(key) {
            Value::Null => Ok(default),
            Value::Bool(b) => Ok(*b),
            _ => Err(invalid()),
        };
        let drop = flag("drop", true)?;
        let puff = flag("puff", false)?;
        let collector = match arg("collector") {
            Value::Null => 0.0,
            Value::Num(n) if n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(n) => *n,
            _ => return Err(invalid()),
        };
        let pieces = match arg("pieces") {
            Value::Null => 16.0,
            Value::Num(n) if n.fract() == 0.0 && (0.0..=16.0).contains(n) => *n,
            _ => return Err(invalid()),
        };
        // Where the world changes: the key the edit lands on, with Auto key on whatever the editor's setting.
        let at = start + length;
        let target = self.block_target(arg("layer"), &Value::Num(at), true)?;
        let rects = rectangles(arg("cells"))?;
        let (value, definition) = match kind {
            Kind::Break => (0, None),
            Kind::Place => {
                let given = self.block_value(arg("block"))?;
                if given.0 == 0 {
                    return Err(EditError::Invalid("errors.blocks.chooseABlockToPlace".into()));
                }
                given
            }
        };
        // Nothing to do where every cell already is as the edit would leave it: a Break of empty cells, a Place over its own block.
        let mut world = target.base.clone();
        let changes = rects.iter().any(|rect| rect_cells(*rect).any(|cell| world.get(cell) != value));
        if !changes {
            return Err(EditError::Invalid(if kind == Kind::Break { "errors.blocks.nothingToBreakHere" } else { "errors.blocks.theseCellsHoldThisBlock" }.into()));
        }
        let mut edit = Edit::default();
        for rect in &rects {
            let step = if value == 0 { world.clear_rect(*rect) } else { world.fill_rect(*rect, value) };
            edit.merge(step.map_err(grid_error)?);
        }
        // The cracks join the palette with the first Break that brings them.
        let palette = self.report.path(&["_styk", "blockPalette"]).and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default();
        let has_cracks = palette.iter().any(|entry| entry.get("id").and_then(Value::as_str) == Some(CRACKS_ID));
        let cracks = match arg("cracks") {
            block @ Value::Obj(_) if kind == Kind::Break && !has_cracks => {
                if block.get("id").and_then(Value::as_str) != Some(CRACKS_ID) {
                    return Err(EditError::Invalid("errors.blocks.invalidBlock".into()));
                }
                Some(block.clone())
            }
            Value::Null | Value::Obj(_) => None,
            _ => return Err(invalid()),
        };
        let label = if kind == Kind::Break { "Break blocks" } else { "Place blocks" };
        let duration = length + if kind == Kind::Break { PIECE_LIFE + if drop { DROP_TIME } else { 0.0 } } else { PUFF_LIFE };
        let layer = target.layer.clone();
        self.movieclip_batch(label, |editor| {
            let definitions: Vec<(u16, Value)> = definition.into_iter().collect();
            let mut clips = editor.vfx_clips();
            let mut ids = Vec::with_capacity(rects.len());
            for rect in &rects {
                let id = editor.draw_uuid()?;
                let effect_id = editor.draw_uuid()?;
                let mut params = Obj::new();
                for (key, n) in [("x", rect.x0), ("y", rect.y0)] {
                    params.set(key, Value::Num(n as f64));
                }
                params.set("width", Value::Num(rect.width() as f64));
                params.set("height", Value::Num(rect.height() as f64));
                match kind {
                    Kind::Break => {
                        params.set("pieces", Value::Num(pieces));
                        params.set("drop", Value::Num(if drop { 1.0 } else { 0.0 }));
                        params.set("collector", Value::Num(collector));
                    }
                    Kind::Place => params.set("puff", Value::Num(if puff { 1.0 } else { 0.0 })),
                }
                let mut effect = editor.create_vfx(if kind == Kind::Break { "blockBreak" } else { "blockPlace" }, &effect_id)?.as_obj().cloned().ok_or_else(invalid)?;
                let mut all = effect.get("params").and_then(Value::as_obj).cloned().unwrap_or_default();
                for (key, value) in params.iter() {
                    all.set(key, value.clone());
                }
                effect.set("params", Value::object(all));
                clips.push(block_clip(&id, &layer, start, duration, Value::object(effect)));
                ids.push(Value::str(&id));
            }
            // The clips first: a clip that ends after the animation lengthens every layer that lasted as long as it (the effects
            // timeline's rule), so the key landed after it, which may lie past the animation's old end, finds every layer there.
            editor.publish_vfx(clips, label)?;
            editor.land(label, &target, true, &edit, &definitions)?;
            if let Some(cracks) = &cracks {
                editor.add_block_definitions(&Value::array(vec![cracks.clone()]))?;
            }
            Ok(Value::array(ids))
        })
    }
}

/// The rectangles a call names: one `{x0, y0, x1, y1}` or a list of them, each at most [`MAX_SIDE`] cells a side and in the world.
fn rectangles(cells: &Value) -> Result<Vec<CellRect>, EditError> {
    let given: Vec<Value> = match cells {
        Value::Obj(_) => vec![cells.clone()],
        other => other.elements().map(|items| items.iter().collect()).filter(|items: &Vec<Value>| !items.is_empty() && items.len() <= 256).ok_or_else(invalid)?,
    };
    given
        .iter()
        .map(|cells| {
            let whole = |key: &str| cells.get(key).and_then(Value::as_f64).filter(|v| v.fract() == 0.0 && v.abs() <= i32::MAX as f64).map(|v| v as i32);
            let (Some(x0), Some(y0), Some(x1), Some(y1)) = (whole("x0"), whole("y0"), whole("x1"), whole("y1")) else { return Err(invalid()) };
            let rect = CellRect::from_corners(styk_blocks::Cell::new(x0, y0), styk_blocks::Cell::new(x1, y1));
            if !rect.in_range() {
                return Err(EditError::Invalid("errors.blocks.outsideTheWorld".into()));
            }
            if rect.width() > MAX_SIDE || rect.height() > MAX_SIDE {
                return Err(crate::invalid_with("errors.blocks.effectCellsTooMany", vec![("side", Value::Num(MAX_SIDE as f64))]));
            }
            Ok(rect)
        })
        .collect()
}

/// Every cell of a rectangle.
fn rect_cells(rect: CellRect) -> impl Iterator<Item = styk_blocks::Cell> {
    (rect.y0..=rect.y1).flat_map(move |y| (rect.x0..=rect.x1).map(move |x| styk_blocks::Cell::new(x, y)))
}

/// A clip of the block layer `layer` holding `effect`, from `start` for `duration` ticks, as `createVfxClip` makes one.
fn block_clip(id: &str, layer: &str, start: f64, duration: f64, effect: Value) -> Value {
    let mut target = Obj::new();
    target.set("kind", Value::str("layer"));
    target.set("id", Value::str(layer));
    let mut clip = Obj::new();
    clip.set("id", Value::str(id));
    clip.set("name", Value::str(""));
    clip.set("target", Value::object(target));
    clip.set("start", Value::Num(start));
    clip.set("duration", Value::Num(duration));
    clip.set("offset", Value::Num(0.0));
    clip.set("enabled", Value::Bool(true));
    clip.set("strength", Value::Num(1.0));
    clip.set("fadeIn", Value::Num(0.0));
    clip.set("fadeOut", Value::Num(0.0));
    clip.set("includeAttached", Value::Bool(false));
    clip.set("effects", Value::array(vec![effect]));
    clip.set("keys", Value::object(Obj::new()));
    Value::object(clip)
}

