//! What the interface and the effects read of a block layer (docs/engine/blocks.md, "Queries"): `blockAt`, the cell under a
//! scene point and its rectangle, and `blockChanges`, the cells that appear or vanish at a key. Reads: nothing changes.
//!
//! Both read the world a key of the layer shows at the tick as the stage draws it: the carrier the frame holds, its world
//! (`Document::block_worlds`), placed through the carrier as the encoder places it (`styk_eval::blocks::Placement`), so a
//! point maps to the cell drawn under it.

use std::sync::Arc;

use styk_blocks::World;
use styk_doc::Value;
use styk_eval::blocks::{BlockLayer, Placement};
use styk_eval::doc::Figure;
use styk_eval::eval::{Frame, Prepared};

use crate::{EditError, Editor};

/// Cells `blockChanges` lists at most: as many as a fill may change. A key that replaces more says how many and lists
/// none of them.
pub const MAX_LISTED_CHANGES: usize = styk_blocks::FILL_CAP;

fn invalid(key: &str) -> EditError {
    EditError::Invalid(key.into())
}

/// Borrow the stored world: copying every chunk handle on hover makes picking scale with
/// the size of the scenery. Only point queries need to build the carrier's geometry.
struct Shown<'d, 'f> {
    id: &'d str,
    world: &'d World,
    slot: usize,
    figure: &'f Arc<Figure>,
}

fn shown<'d: 'f, 'f>(prepared: &'d Prepared, layer: &str, frame: &'f Frame) -> Option<Shown<'d, 'f>> {
    let doc = &prepared.doc;
    let layers = doc.layers.as_deref()?;
    let (slot, figure) = frame.objects.iter().enumerate().find_map(|(slot, object)| {
        let figure = object.figure_override.as_ref().or_else(|| doc.figure(object.figure))?;
        (figure.block_world.is_some() && layers.layer_of(object.uid) == layer).then_some((slot, figure))
    })?;
    let (id, stored) = doc.block_worlds.get_key_value(figure.block_world.as_deref()?)?;
    Some(Shown { id, world: &stored.world, slot, figure })
}

impl Editor {
    /// The block layer `{layer}` of the arguments, refused when it is not one.
    fn block_layer_arg(&self, args: &Value) -> Result<(Arc<Prepared>, String, BlockLayer), EditError> {
        let prepared = self.prepared()?;
        let layer = args.get("layer").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| self.active_layer());
        let settings = prepared.doc.layers.as_deref().and_then(|layers| layers.block_layer(&layer)).copied().ok_or_else(|| invalid("errors.blocks.chooseABlockLayer"))?;
        Ok((prepared, layer, settings))
    }

    /// `blockAt({layer, tick, x, y, camera})`: the cell of the block layer `layer` under the point `(x, y)` at `tick` (the playhead
    /// when not given). The point and the answer are in the layer's own space, scene units before any parallax, as the editing
    /// gestures take their points: `{cell: [x, y], value, id, name, rect: [x, y, width, height], world, parallax: [dx, dy]}` with
    /// `value` 0 and `id` and `name` null for an empty cell, `rect` the cell's square, and `parallax` how far the stage seen
    /// through the scene camera moves the layer at the tick (with `camera` true; zero without): a pointer through the camera is
    /// that much off, and the square is drawn that much moved. `null` where the layer shows no world at the tick or the point maps
    /// to no cell. Refused for a layer that is not a block layer.
    pub(crate) fn block_at(&self, args: &Value) -> Result<String, EditError> {
        let number = |key: &str| args.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or_else(|| EditError::Invalid("blockAt needs the point it reads (x and y)".into()));
        let (x, y) = (number("x")?, number("y")?);
        let (prepared, layer, settings) = self.block_layer_arg(args)?;
        let tick = args.get("tick").and_then(Value::as_f64).filter(|t| t.is_finite()).unwrap_or(self.tick);
        let camera = args.get("camera").is_some_and(Value::truthy);
        let frame = prepared.block_query_frame(&layer, tick, camera);
        let Some(shown) = shown(&prepared, &layer, &frame) else { return Ok("null".into()) };
        let offset = if camera { frame.parallax.as_ref().map_or([0.0, 0.0], |p| p.of_layer(&layer)) } else { [0.0, 0.0] };
        let scene = styk_eval::geometry::build_only(&prepared.doc, &frame, &[shown.slot]);
        let placement = scene.items.iter().find(|it| it.slot as usize == shown.slot)
            .and_then(|it| Placement::of(shown.figure, it)).unwrap_or(Placement::IDENTITY);
        let Some(local) = placement.inverse([x, y]) else { return Ok("null".into()) };
        let grid = settings.grid();
        let Some(cell) = grid.cell_at(local[0], local[1]).filter(|cell| cell.in_range()) else { return Ok("null".into()) };
        let value = shown.world.get(cell);
        let block = (value > 0).then(|| prepared.doc.block_palette.get(value as usize - 1)).flatten();
        let [x0, y0, x1, y1] = placement.bounds(grid.cell_rect(cell));
        let mut out = styk_doc::Obj::new();
        out.set("cell", Value::nums(&[cell.x as f64, cell.y as f64]));
        out.set("value", Value::Num(value as f64));
        out.set("id", block.map_or(Value::Null, |b| Value::str(&b.id)));
        out.set("name", block.map_or(Value::Null, |b| Value::str(&b.name)));
        out.set("rect", Value::nums(&[x0, y0, x1 - x0, y1 - y0]));
        out.set("world", Value::str(shown.id));
        out.set("parallax", Value::nums(&offset));
        Ok(styk_doc::json::to_string(&Value::object(out)))
    }

    /// `blockChanges({layer, tick})`: the cells of the block layer `layer` whose block differs between the tick before `tick` and
    /// `tick` (a key there), found chunk by chunk with the chunks the two worlds share skipped unread: `{key, world, before,
    /// total, cells: [x, y, before, after, …]}` (`before` and `after` cell values, 0 for empty: a cell appears where `before` is 0
    /// and vanishes where `after` is). `key` is false and `cells` empty where the layer shows the same world on both ticks;
    /// `world` and `before` name the worlds compared (null for none). More than [`MAX_LISTED_CHANGES`] cells are counted in
    /// `total` and not listed.
    pub(crate) fn block_changes(&self, args: &Value) -> Result<String, EditError> {
        let (prepared, layer, _) = self.block_layer_arg(args)?;
        let tick = args.get("tick").and_then(Value::as_f64).filter(|t| t.is_finite()).unwrap_or(self.tick).floor();
        let at = |tick| {
            let frame = prepared.block_query_frame(&layer, tick, false);
            shown(&prepared, &layer, &frame).map(|s| (s.id, s.world))
        };
        let now = at(tick);
        let before = if tick >= 1.0 { at(tick - 1.0) } else { None };
        let empty = World::new();
        let same_world = now.map(|s| s.0) == before.map(|s| s.0);
        let (total, changes) = if same_world {
            (0, Vec::new())
        } else {
            before.map_or(&empty, |s| s.1).changes_to_limited(now.map_or(&empty, |s| s.1), MAX_LISTED_CHANGES)
        };
        let mut out = styk_doc::Obj::new();
        out.set("key", Value::Bool(!same_world));
        out.set("world", now.map_or(Value::Null, |s| Value::str(s.0)));
        out.set("before", before.map_or(Value::Null, |s| Value::str(s.0)));
        out.set("total", Value::Num(total as f64));
        let listed: Vec<f64> = changes.iter().flat_map(|c| [c.cell.x as f64, c.cell.y as f64, c.before as f64, c.after as f64]).collect();
        out.set("cells", Value::nums(&listed));
        Ok(styk_doc::json::to_string(&Value::object(out)))
    }
}
