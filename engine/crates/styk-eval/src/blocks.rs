//! Block layers in the typed document (docs/engine/blocks.md, "The document's side").
//!
//! A block layer is an ordinary layer whose record carries `blocks` (its cell size, origin, darken and tint, read into
//! [`BlockLayer`]); the document's palette (`_styk.blockPalette`) is read into [`BlockDef`]s, each block's picture interned
//! in the document's images; and every world state a key of a block layer shows (`_styk.blockWorlds[id]`) is read into a
//! [`BlockWorld`]: a [`styk_blocks::World`] whose chunks the loader reads once per stored array, so keys, history entries and
//! copies that share a chunk share its typed form too. A key names its world through a carrier figure
//! (`_styk.blocks.world`, [`crate::doc::Figure::block_world`]), as a drawing layer's key names its cel.
//!
//! Nothing here is drawn yet: the draw list knows no block record, and a carrier draws its one transparent pixel.

use std::sync::Arc;

use styk_blocks::{Grid, World};
use styk_doc::Value;

/// Game ticks a second: a block picture's frame time counts them.
pub const GAME_TICKS_PER_SECOND: f64 = 20.0;

/// `_styk.layers.byId[id].blocks`: the settings of a block layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockLayer {
    /// Scene units along a cell's side, from `styk_blocks::MIN_CELL_SIZE` to `MAX_CELL_SIZE`.
    pub cell: i32,
    /// Where the top-left corner of cell (0, 0) is, in scene units.
    pub origin: [i32; 2],
    /// How much darker the layer is drawn, from 0 (as it is) to 1 (black).
    pub darken: f64,
    /// The colour the layer is multiplied by, or none.
    pub tint: Option<[u8; 3]>,
}

impl BlockLayer {
    /// The grid every caller maps scene points and cells through (`styk_blocks::Grid`).
    pub fn grid(&self) -> Grid {
        Grid::new(self.cell, self.origin[0], self.origin[1]).expect("a block layer's cell size was checked when it was read")
    }
}

/// One block of the document's palette (`_styk.blockPalette[i]`): a cell that holds `i + 1` shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockDef {
    /// The block's stable name (`minecraft:stone`): changing pack replaces pictures by it and never cells.
    pub id: Arc<str>,
    pub name: Arc<str>,
    /// Its picture in `Document::images`: `frames` frames of the same square size stacked downwards. `None` when the picture
    /// cannot be read (the load notes it).
    pub image: Option<u32>,
    pub frames: u32,
    /// Game ticks each frame shows.
    pub frametime: u32,
    /// The frames in the order they show, each below `frames`; empty for every frame in turn.
    pub order: Arc<[u32]>,
    /// The colour the picture is multiplied by (grass, leaves, water), or none.
    pub tint: Option<[u8; 3]>,
    /// The picture's mean colour, RGBA: what a cell too small to show its picture is drawn in.
    pub mean: [u8; 4],
}

impl BlockDef {
    /// The frame of the picture shown `seconds` into the scene: the frames advance every `frametime` game ticks and repeat.
    pub fn frame_at(&self, seconds: f64) -> u32 {
        let steps = if self.order.is_empty() { self.frames } else { self.order.len() as u32 };
        if steps <= 1 || !seconds.is_finite() || seconds <= 0.0 {
            return self.order.first().copied().unwrap_or(0).min(self.frames.saturating_sub(1));
        }
        let step = (seconds * GAME_TICKS_PER_SECOND / self.frametime.max(1) as f64).floor() as u64 % steps as u64;
        let frame = if self.order.is_empty() { step as u32 } else { self.order[step as usize] };
        frame.min(self.frames.saturating_sub(1))
    }
}

/// A world state (`_styk.blockWorlds[id]`): the cells one or more keys of a block layer show.
#[derive(Clone, Debug)]
pub struct BlockWorld {
    /// The block layer the world belongs to.
    pub layer: Arc<str>,
    pub world: World,
}

fn whole(v: Option<&Value>) -> Option<i32> {
    let n = v?.as_f64()?;
    (n.fract() == 0.0 && n.abs() <= i32::MAX as f64).then_some(n as i32)
}

/// `#rrggbb` as three bytes.
pub fn hex_colour(v: Option<&Value>) -> Option<[u8; 3]> {
    let text = v?.as_str()?;
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// The settings of a layer record's `blocks`, or `None` when the layer has none or they do not make sense (the editor's load
/// refuses those; a tool that opens a file as it is reads the layer as an empty one).
pub fn layer(record: &Value) -> Option<BlockLayer> {
    let blocks = record.get("blocks").filter(|b| b.is_object())?;
    let cell = whole(blocks.get("cell")).filter(|c| (styk_blocks::MIN_CELL_SIZE..=styk_blocks::MAX_CELL_SIZE).contains(c))?;
    let origin = blocks.get("origin");
    let origin = [whole(origin.and_then(|o| o.get("x"))).unwrap_or(0), whole(origin.and_then(|o| o.get("y"))).unwrap_or(0)];
    Grid::new(cell, origin[0], origin[1]).ok()?;
    let shade = blocks.get("shade");
    let darken = shade.and_then(|s| s.get("darken")).and_then(Value::as_f64).filter(|d| d.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
    let tint = hex_colour(shade.and_then(|s| s.get("tint")));
    Some(BlockLayer { cell, origin, darken, tint })
}

/// A palette entry, its picture already interned as `image`. `None` for an entry without an id.
pub fn definition(entry: &Value, image: Option<u32>) -> Option<BlockDef> {
    let id: Arc<str> = Arc::from(entry.get("id")?.as_str().filter(|id| !id.is_empty())?);
    let name: Arc<str> = Arc::from(entry.get("name").and_then(Value::as_str).unwrap_or(&id));
    let count = |key: &str| whole(entry.get(key)).filter(|n| *n >= 1).map(|n| n as u32).unwrap_or(1);
    let frames = count("frames");
    let frametime = count("frametime");
    let order: Arc<[u32]> = entry
        .get("order")
        .and_then(Value::numbers)
        .filter(|order| order.iter().all(|f| f.fract() == 0.0 && *f >= 0.0 && *f < frames as f64))
        .map(|order| order.into_iter().map(|f| f as u32).collect())
        .unwrap_or_else(|| Arc::from(Vec::new()));
    let mean = entry
        .get("mean")
        .and_then(Value::numbers)
        .filter(|m| m.len() == 4 && m.iter().all(|c| c.fract() == 0.0 && (0.0..=255.0).contains(c)))
        .map(|m| [m[0] as u8, m[1] as u8, m[2] as u8, m[3] as u8])
        .unwrap_or([0, 0, 0, 0]);
    Some(BlockDef { id, name, image, frames, frametime, order, tint: hex_colour(entry.get("tint")), mean })
}
