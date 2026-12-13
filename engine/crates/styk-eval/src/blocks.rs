//! Block layers in the typed document (docs/engine/blocks.md, "The document's side").
//!
//! A block layer is an ordinary layer whose record carries `blocks` (its cell size, origin, darken and tint, read into
//! [`BlockLayer`]); the document's palette (`_styk.blockPalette`) is read into [`BlockDef`]s, each block's picture interned
//! in the document's images; and every world state a key of a block layer shows (`_styk.blockWorlds[id]`) is read into a
//! [`BlockWorld`]: a [`styk_blocks::World`] whose chunks the loader reads once per stored array, so keys, history entries and
//! copies that share a chunk share its typed form too. A key names its world through a carrier figure
//! (`_styk.blocks.world`, [`crate::doc::Figure::block_world`]), as a drawing layer's key names its cel.
//!
//! The encoder draws a carrier as its world's chunks (`drawlist::blocks`); the queries that map a scene point to a cell are
//! `styk_edit`'s (`blockAt`, `blockChanges`).

use std::sync::Arc;

use styk_blocks::{Cell, Grid};
use styk_doc::Value;

/// The grid of cells a world holds (`styk_blocks::World`), for crates that hand worlds to the encoder without depending on the
/// grid's crate (`drawlist::Overrides::block_worlds`).
pub use styk_blocks::World;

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

/// Where a carrier puts its world: the point of the scene that layer space's origin lands on, and layer space's unit along x
/// and along y there. A carrier rests at the origin with its one segment along x, so outside movieclips this is the identity
/// and a world's corners are its grid's own, exactly; inside one, the movieclip's turn, scale and mirroring come with the
/// carrier's item. Drags and parallax move the carrier's object as a whole and are not part of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub origin: [f64; 2],
    pub x: [f64; 2],
    pub y: [f64; 2],
}

impl Placement {
    /// The placement of the carrier item `it` of `figure` (its one picture segment), or `None` for a segment of no length.
    pub fn of(figure: &crate::doc::Figure, it: &crate::geometry::Item) -> Option<Placement> {
        let rest = figure.segments.get(it.index as usize).map_or(1.0, |s| s.length);
        if !(rest.is_finite() && rest != 0.0) {
            return None;
        }
        let x = [(it.end[0] - it.start[0]) / rest, (it.end[1] - it.start[1]) / rest];
        let flip = if it.image_text_flags { -1.0 } else { 1.0 };
        let y = [-x[1] * flip, x[0] * flip];
        let placed = Placement { origin: it.start, x, y };
        placed.origin.iter().chain(&placed.x).all(|v| v.is_finite()).then_some(placed)
    }

    /// The identity: layer space is the scene's.
    pub const IDENTITY: Placement = Placement { origin: [0.0, 0.0], x: [1.0, 0.0], y: [0.0, 1.0] };

    /// A point of layer space in the scene.
    pub fn point(&self, p: [f64; 2]) -> [f64; 2] {
        [self.origin[0] + p[0] * self.x[0] + p[1] * self.y[0], self.origin[1] + p[0] * self.x[1] + p[1] * self.y[1]]
    }

    /// A point of the scene in layer space, or `None` where the placement squeezes the plane flat.
    pub fn inverse(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        let det = self.x[0] * self.y[1] - self.x[1] * self.y[0];
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (dx, dy) = (p[0] - self.origin[0], p[1] - self.origin[1]);
        Some([(dx * self.y[1] - dy * self.y[0]) / det, (self.x[0] * dy - self.x[1] * dx) / det])
    }

    /// The scene rectangle `[x0, y0, x1, y1]` that holds a rectangle of layer space.
    pub fn bounds(&self, r: styk_blocks::Rect) -> [f64; 4] {
        let corners = [[r.x, r.y], [r.x + r.w, r.y], [r.x, r.y + r.h], [r.x + r.w, r.y + r.h]].map(|c| self.point(c));
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for c in corners {
            for axis in 0..2 {
                lo[axis] = lo[axis].min(c[axis]);
                hi[axis] = hi[axis].max(c[axis]);
            }
        }
        [lo[0], lo[1], hi[0], hi[1]]
    }
}

impl crate::eval::Prepared {
    /// Sample a block carrier for a read, not a render. An ordinary block key holds a single
    /// independent carrier; sample its actual track (including retiming, interpolation and blanks)
    /// without building every other layer. Joins, movieclips, complex source poses, native timelines
    /// and a camera that can move this layer still use the full evaluated frame.
    pub fn block_query_frame(&self, layer: &str, tick: f64, camera: bool) -> crate::eval::Frame {
        if let Some(layers) = self.doc.layers.as_deref()
            && self.doc.sheet.is_some()
            && layers.order.iter().any(|id| id == layer)
            && !(camera && layers.parallax.iter().any(|(id, _)| id == layer))
        {
            let Some(frame) = self.layer_frame(layer, tick) else { return crate::eval::Frame::default() };
            if let [object] = frame.objects.as_slice()
                && frame.draw_order.as_slice() == [0]
                && object.join.is_none()
                && layers.layer_of(object.uid) == layer
                && object.figure_override.is_none()
                && self.doc.figure(object.figure)
                    .is_some_and(|figure| figure.block_world.is_some() && figure.movieclip.is_none())
            {
                return frame;
            }
        }
        self.evaluate(tick)
    }
}

/// The keys of the block layer `layer` from its sheet track, in order: each key's tick and the world it shows (`None` for a
/// blank key, or one whose carrier names a world the document lacks), held until the next key; `end` is where the layer's
/// exposure ends. This reads the stored keys as `sampleLayerSheet` does for a block layer (whose keys hold and carry no
/// movieclip patches) without evaluating a frame: what an effect of the layer reads of its world on other frames
/// ([`crate::vfx::blocks`]).
pub struct LayerKeys<'d> {
    doc: &'d crate::doc::Document,
    layer: &'d str,
    track: &'d crate::doc::SheetTrack,
}

impl<'d> LayerKeys<'d> {
    pub fn of(doc: &'d crate::doc::Document, layer: &'d str) -> Option<LayerKeys<'d>> {
        let track = doc.sheet.as_ref()?.tracks.get(layer)?;
        Some(LayerKeys { doc, layer, track })
    }

    /// Where the layer's exposure ends: past it the layer shows nothing.
    pub fn end(&self) -> u32 {
        self.track.end
    }

    /// The world shown at `tick` (`None` for nothing: before the first key, past the end, a blank key).
    pub fn world_at(&self, tick: i64) -> Option<&'d World> {
        if tick < 0 || tick >= self.track.end as i64 {
            return None;
        }
        let key = self.track.keys.iter().rev().find(|k| !k.patch_only && k.tick as i64 <= tick)?;
        self.world_of(key)
    }

    /// The keys after `from` and before `to` (ticks), with the world each shows. Where the exposure ends is not a key: a block
    /// that stops showing there did not change.
    pub fn between(&self, from: i64, to: i64) -> impl Iterator<Item = (i64, Option<&'d World>)> + '_ {
        let end = self.track.end as i64;
        self.track
            .keys
            .iter()
            .filter(move |k| !k.patch_only && (k.tick as i64) > from && (k.tick as i64) < to && (k.tick as i64) < end)
            .map(|k| (k.tick as i64, self.world_of(k)))
    }

    fn world_of(&self, key: &crate::doc::SheetKey) -> Option<&'d World> {
        let crate::doc::SheetValue::Frame(Some(id)) = &key.value else { return None };
        let frame = self.doc.pose_source(id)?;
        frame.objects.iter().find_map(|object| {
            let world = self.doc.figure(object.figure)?.block_world.as_deref()?;
            let stored = self.doc.block_worlds.get(world)?;
            (&*stored.layer == self.layer).then_some(&stored.world)
        })
    }
}

/// The document among `root` and its movieclips' documents that holds `figure` (by identity).
pub fn document_of<'d>(root: &'d crate::doc::Document, figure: &Arc<crate::doc::Figure>) -> Option<&'d crate::doc::Document> {
    let mut stack = vec![root];
    while let Some(at) = stack.pop() {
        if at.figures.iter().any(|f| Arc::ptr_eq(f, figure)) {
            return Some(at);
        }
        stack.extend(at.figures.iter().filter_map(|f| f.movieclip.as_ref()).map(|clip| &*clip.document));
    }
    None
}

/// The world a carrier item shows, with the document that holds it and its layer's settings: a carrier outside movieclips is
/// `root`'s, one inside is the movieclip document's that holds its figure.
pub fn carrier_world<'d>(root: &'d crate::doc::Document, figure: &Arc<crate::doc::Figure>, it: &crate::geometry::Item) -> Option<(&'d crate::doc::Document, &'d BlockWorld, &'d BlockLayer)> {
    let id = figure.block_world.as_deref()?;
    let doc = if it.chain == crate::geometry::NO_CHAIN { root } else { document_of(root, figure)? };
    let world = doc.block_worlds.get(id)?;
    let layer = doc.layers.as_deref()?.block_layer(&world.layer)?;
    Some((doc, world, layer))
}

/// The scene rectangle `[x0, y0, x1, y1]` the cells a carrier's world holds cover (its filled cells' bounds, placed), or `None`
/// for an empty world or one that is not there: what measuring the carrier's artwork reads (alignment, a camera fitted to a
/// selection) in place of its transparent pixel.
pub fn carrier_bounds(root: &crate::doc::Document, figure: &Arc<crate::doc::Figure>, it: &crate::geometry::Item) -> Option<[f64; 4]> {
    let (_, world, layer) = carrier_world(root, figure, it)?;
    let cells = world.world.bounds()?;
    let grid = layer.grid();
    let (a, b) = (grid.cell_rect(Cell::new(cells.x0, cells.y0)), grid.cell_rect(Cell::new(cells.x1, cells.y1)));
    let rect = styk_blocks::Rect { x: a.x, y: a.y, w: b.x + b.w - a.x, h: b.y + b.h - a.y };
    Some(Placement::of(figure, it)?.bounds(rect))
}
