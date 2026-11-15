//! Breaking and placing blocks (docs/BLOCKS.md "Breaking, placing and drops"): what the Break and Place effects of a block
//! layer draw at a tick.
//!
//! A clip of a block layer (a layer target, [`super::Target::Layer`]) names a rectangle of its cells. Nothing of a picture is
//! stored: for each cell the effect reads the layer's world from its keys ([`crate::blocks::LayerKeys`]) and finds its
//! *moment*, the first frame inside the clip where the cell changes as the effect says it does (Break: the block it held on
//! the clip's first frame leaves; Place: the block it holds on the clip's last frame arrives). A cell that does not change
//! inside the clip draws nothing. Everything is drawn inside the clip's range.
//!
//! What is drawn is a list of [`Sprite`]s in the layer's own space (scene units before the carrier's placement): a rectangle
//! of a palette picture's frame over a parallelogram. The encoder (`drawlist::blocks`) turns each into a `K_IMAGE | F_FACE`
//! record in the carrier's place. Motion is drawn, never stored: [`fastmath`] and integer hashes of the clip and the cell,
//! the same on every platform.

use super::generated::fastmath;
use super::generated::particle::{hash, pcg};
use super::{Clip, Kind, Params, Target};
use crate::blocks::LayerKeys;
use crate::doc::Document;
use styk_blocks::{Cell, World};

/// Cells a clip names at most (`width × height`, each from 1 to 8).
pub const MAX_CELLS: u32 = 64;
/// The palette entry of the cracks: ten square frames stacked downwards, the stage of a crack in each.
pub const CRACKS_ID: &str = "effect/cracks";
/// Crack stages.
pub const CRACK_STAGES: u32 = 10;
/// Frames a broken block's pieces fly for.
pub const PIECE_LIFE: f64 = 14.0;
/// Frames of a Break clip after its moment that a drop is given by default (the command's aftermath).
pub const DROP_TIME: f64 = 36.0;
/// Frames a drop takes to fly to the figure that collects it, at most (and at most half the time after the moment).
pub const COLLECT_TIME: f64 = 8.0;
/// Frames a placed block's puff lasts.
pub const PUFF_LIFE: f64 = 8.0;
/// A placed block's size, as a share of the cell, when it starts to grow.
pub const PLACE_FROM: f64 = 0.7;

/// What a sprite shows of its picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picture {
    /// A block of the palette (its index), in the frame its animation shows at the tick, multiplied by its tint.
    Block(u32),
    /// A stage of the cracks (`CRACKS_ID`), by its frame.
    Cracks { entry: u32, stage: u32 },
}

/// One rectangle of a picture drawn over the parallelogram `o + s·u + t·v` of layer space (`s`, `t` from 0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub picture: Picture,
    /// The rectangle of the picture's frame, in shares of its side: `[x0, y0, x1, y1]`.
    pub rect: [f64; 4],
    pub o: [f64; 2],
    pub u: [f64; 2],
    pub v: [f64; 2],
    /// Opacity, 0 to 1: the clip's strength, fades and opacity, and the sprite's own fade.
    pub alpha: f64,
}

/// The cells, the clip's opacity at the tick and what an effect does.
struct Run<'a> {
    clip: &'a Clip,
    kind: Kind,
    params: &'a Params,
    alpha: f64,
    /// The clip's first and last frames (`end` the frame after its last), whole ticks.
    start: i64,
    end: i64,
}

/// Where the figure with this unique id has its origin, in the layer's own space; `None` when it is not in the frame.
pub type Origins<'a> = &'a dyn Fn(u32) -> Option<[f64; 2]>;

/// The clips of the block layer `layer` (`layer-<n>`) whose effects draw at `tick`.
pub fn clips_at<'d>(doc: &'d Document, layer: &str, tick: f64) -> impl Iterator<Item = &'d std::sync::Arc<Clip>> + 'd {
    let number = super::parse::layer_number(layer);
    doc.vfx_clips.iter().flat_map(move |clips| clips.of_layer(number.unwrap_or(0))).filter(move |clip| {
        clip.enabled && clip.strength > 0.0 && clip.contains(tick) && clip.has_block_effects() && number.is_some()
    })
}

/// Whether the document holds an effect of a block layer at all: frames of a document without one do no work here.
pub fn document_has(doc: &Document) -> bool {
    doc.vfx_clips.as_ref().is_some_and(|clips| !clips.layers.is_empty())
}

/// What the effects of the block layer `layer` draw at `tick`, appended to `out` in the clips' saved order, each clip's cells
/// row by row: cracks, then pieces, then drops, then growing blocks and their puffs.
pub fn draw(doc: &Document, layer: &str, tick: f64, origins: Origins<'_>, out: &mut Vec<Sprite>) {
    if !tick.is_finite() || !document_has(doc) {
        return;
    }
    let Some(settings) = doc.layers.as_deref().and_then(|layers| layers.block_layer(layer)).copied() else { return };
    let Some(keys) = LayerKeys::of(doc, layer) else { return };
    let grid = settings.grid();
    let cracks = doc.block_palette.iter().position(|def| &*def.id == CRACKS_ID).map(|i| i as u32);
    let fps = if doc.fps.is_finite() && doc.fps > 0.0 { doc.fps } else { 24.0 };
    for clip in clips_at(doc, layer, tick) {
        // Keys sampled only when the clip has any (its opacity could be keyed); its other values are not keyed by the interface.
        let sampled;
        let effects: &[std::sync::Arc<super::Effect>] = if clip.channels.is_empty() {
            &clip.effects
        } else {
            sampled = clip.sample(tick, false);
            &sampled
        };
        let fade = match clip.duration {
            Some(duration) => clip.fade((tick - clip.start).clamp(0.0, duration)),
            None => 1.0,
        };
        for effect in effects.iter().filter(|e| e.enabled && e.kind().is_block()) {
            let alpha = clip.strength * fade * effect.params.effect_strength();
            if alpha <= 0.0 {
                continue;
            }
            let start = clip.start as i64;
            let end = clip.duration.map_or(i64::MAX, |d| (clip.start + d) as i64);
            let run = Run { clip, kind: effect.kind(), params: &effect.params, alpha, start, end };
            let (x0, y0, w, h) = cells(&effect.params);
            for y in y0..y0 + h {
                for x in x0..x0 + w {
                    let cell = Cell::new(x, y);
                    if !cell.in_range() {
                        continue;
                    }
                    let r = grid.cell_rect(cell);
                    let place = Place { corner: [r.x, r.y], side: r.w, below: Cell::new(x, y + 1), cell, cracks };
                    match run.kind {
                        Kind::BlockBreak => broken(&run, &keys, &place, tick, origins, out),
                        Kind::BlockPlace => placed(&run, &keys, &place, tick, out),
                        _ => {}
                    }
                }
            }
        }
    }
    // A block's picture shows the frame its animation is at, as the world's cells do.
    let seconds = tick / fps;
    for sprite in out.iter_mut() {
        if let Picture::Block(index) = sprite.picture
            && let Some(def) = doc.block_palette.get(index as usize)
        {
            let frame = def.frame_at(seconds) as f64;
            sprite.rect[1] += frame;
            sprite.rect[3] += frame;
        }
    }
}

/// The cells an effect names: its top-left cell, width and height, at most [`MAX_CELLS`] cells.
pub fn cells(params: &Params) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = match params {
        Params::BlockBreak(p) => (p.x, p.y, p.width, p.height),
        Params::BlockPlace(p) => (p.x, p.y, p.width, p.height),
        _ => (0, 0, 0, 0),
    };
    (x, y, w.clamp(0, 8) as i32, h.clamp(0, 8) as i32)
}

struct Place {
    /// The cell's top-left corner and side, in layer space.
    corner: [f64; 2],
    side: f64,
    cell: Cell,
    /// The cell under it, which pieces bounce on and a drop rests on when it holds a block.
    below: Cell,
    /// The cracks' palette entry, when the document has one.
    cracks: Option<u32>,
}

fn value(world: Option<&World>, cell: Cell) -> u16 {
    world.map_or(0, |w| w.get(cell))
}

/// The seed of a cell of a clip: the clip's identity and the cell.
fn seed(clip: &Clip, cell: Cell) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for byte in clip.id.bytes() {
        h = (h ^ byte as u32).wrapping_mul(0x0100_0193);
    }
    pcg(h ^ pcg((cell.x as u32).wrapping_mul(73_856_093) ^ (cell.y as u32).wrapping_mul(19_349_663)))
}

/// A square of side `size` centred on `centre`, turned by `angle`, showing `rect` of `picture`.
fn square(picture: Picture, rect: [f64; 4], centre: [f64; 2], size: f64, angle: f64, alpha: f64) -> Sprite {
    let (sin, cos) = if angle == 0.0 { (0.0, 1.0) } else { fastmath::sin_cos(angle) };
    let u = [cos * size, sin * size];
    let v = [-sin * size, cos * size];
    let o = [centre[0] - (u[0] + v[0]) / 2.0, centre[1] - (u[1] + v[1]) / 2.0];
    Sprite { picture, rect, o, u, v, alpha }
}

fn whole(picture: Picture) -> [f64; 4] {
    match picture {
        Picture::Cracks { stage, .. } => [0.0, stage as f64, 1.0, stage as f64 + 1.0],
        Picture::Block(_) => [0.0, 0.0, 1.0, 1.0],
    }
}

/// Break: cracks until the moment, then the pieces, then the drop.
fn broken(run: &Run<'_>, keys: &LayerKeys<'_>, place: &Place, tick: f64, origins: Origins<'_>, out: &mut Vec<Sprite>) {
    let Params::BlockBreak(p) = run.params else { return };
    let block = value(keys.world_at(run.start), place.cell);
    if block == 0 {
        return;
    }
    // The moment: the first key inside the clip where the cell no longer holds the block.
    let Some((moment, after)) = keys.between(run.start, run.end).find(|(_, world)| value(*world, place.cell) != block) else { return };
    let side = place.side;
    let index = block as u32 - 1;
    let t = tick - moment as f64;
    if t < 0.0 {
        // Cracks, in ten even stages from the clip's start to the moment.
        let Some(entry) = place.cracks else { return };
        let span = (moment - run.start).max(1) as f64;
        let stage = (((tick - run.start as f64) / span * CRACK_STAGES as f64).floor().max(0.0) as u32).min(CRACK_STAGES - 1);
        let picture = Picture::Cracks { entry, stage };
        out.push(Sprite { picture, rect: whole(picture), o: place.corner, u: [side, 0.0], v: [0.0, side], alpha: run.alpha });
        return;
    }
    let s = seed(run.clip, place.cell);
    // The top of the cell below, when it holds a block: what pieces bounce on and a drop rests on.
    let floor = (value(after, place.below) != 0).then(|| place.corner[1] + side);
    if t < PIECE_LIFE {
        pieces(p.pieces, s, place, index, floor, t, run.alpha, out);
    }
    if p.drop {
        let collector = (p.collector != 0).then(|| origins(p.collector)).flatten();
        drop(s, place, index, floor, t, run.end.saturating_sub(moment) as f64, collector, run.alpha, out);
    }
}

/// The block's sixteen pieces (a quarter of its side), `count` of them chosen by the seed, `t` frames after the moment.
#[allow(clippy::too_many_arguments)]
fn pieces(count: u32, s: u32, place: &Place, block: u32, floor: Option<f64>, t: f64, alpha: f64, out: &mut Vec<Sprite>) {
    let side = place.side;
    let quarter = side / 4.0;
    // The pieces that fly: the `count` with the lowest hashes.
    let mut order: [(u32, u8); 16] = std::array::from_fn(|n| (pcg(s ^ (n as u32).wrapping_mul(0x9E37_79B9)), n as u8));
    order.sort_unstable();
    let gravity = 0.022 * side;
    let life = PIECE_LIFE;
    let fade = ((life - t) / 4.0).clamp(0.0, 1.0);
    // On the moment the pieces have flown a frame already, so the block never seems to be there one frame more. Each starts a little
    // off its place in the block and at a size of its own, smaller than a quarter, and darts out quickly before drag slows it, so the
    // burst never reads as the block cut into a grid; they shrink as they fall.
    let t = t + 1.0;
    // Sideways speed decays by DRAG a frame: the distance after t frames is v·(1 − DRAGᵗ)/(1 − DRAG).
    const DRAG: f64 = 0.86;
    let ln_drag = fastmath::ln(DRAG);
    let reach = |v: f64, t: f64| v * (1.0 - fastmath::exp(t * ln_drag)) / (1.0 - DRAG);
    for &(_, n) in order.iter().take(count.min(16) as usize) {
        let (i, j) = ((n % 4) as f64, (n / 4) as f64);
        let k = n as f64;
        let size = quarter * (0.55 + 0.3 * hash(k, 4, s)) * (1.0 - 0.45 * t / (life + 1.0));
        // Outwards from where it was in the block and up, a little different for each piece.
        let vx = ((i - 1.5) * 0.075 + (hash(k, 1, s) - 0.5) * 0.06) * side;
        let vy = (-0.10 - hash(k, 2, s) * 0.07 + (j - 1.5) * 0.015) * side;
        let x0 = place.corner[0] + (i + 0.5) * quarter + (hash(k, 5, s) - 0.5) * 0.16 * side;
        let y0 = place.corner[1] + (j + 0.5) * quarter + (hash(k, 6, s) - 0.5) * 0.16 * side;
        let (mut x, mut y) = (x0 + reach(vx, t), y0 + vy * t + 0.5 * gravity * t * t);
        let half = size / 2.0;
        if let Some(floor) = floor {
            let ground = floor - half;
            // When it lands: y0 + vy·t + g·t²/2 = ground, the later root.
            let c = y0 - ground;
            let disc = vy * vy - 2.0 * gravity * c;
            if disc >= 0.0 {
                let landed = (-vy + disc.sqrt()) / gravity;
                if landed >= 0.0 && t > landed {
                    // One bounce, a third of the speed it landed with, then it lies and slides a few frames more to a stop.
                    let speed = -(vy + gravity * landed) * 0.33;
                    let dt = t - landed;
                    let up = (-speed / gravity).max(0.0);
                    let bounce = if dt < 2.0 * up { speed * dt + 0.5 * gravity * dt * dt } else { 0.0 };
                    y = (ground + bounce).min(ground);
                    x = x0 + reach(vx, t.min(landed + 4.0));
                }
            }
        }
        let spin = (hash(k, 3, s) - 0.5) * 0.18 * t;
        let rect = [i / 4.0, j / 4.0, (i + 1.0) / 4.0, (j + 1.0) / 4.0];
        out.push(square(Picture::Block(block), rect, [x, y], size, spin, alpha * fade));
    }
}

/// The drop, `t` frames after the moment of a clip that ends `left` frames after it: it hops out, bobs where the block was
/// (on the cell below when that holds a block), and with a `collector` flies to it over the clip's last frames.
#[allow(clippy::too_many_arguments)]
fn drop(s: u32, place: &Place, block: u32, floor: Option<f64>, t: f64, left: f64, collector: Option<[f64; 2]>, alpha: f64, out: &mut Vec<Sprite>) {
    if t >= left {
        return;
    }
    let side = place.side;
    let size = side / 3.0;
    let centre_x = place.corner[0] + side / 2.0;
    let rest_y = match floor {
        Some(floor) => floor - size / 2.0 - side * 0.08,
        None => place.corner[1] + side / 2.0,
    };
    // A hop out over its first six frames, then a slow bob, each drop at its own phase.
    let hop = if t < 6.0 { let q = t / 6.0; side * 0.22 * 4.0 * q * (1.0 - q) } else { 0.0 };
    let phase = hash(0.0, 7, s) * std::f64::consts::TAU;
    let bob = if t < 6.0 { 0.0 } else { fastmath::sin((t - 6.0) * std::f64::consts::TAU / 32.0 + phase) * side * 0.045 };
    let mut centre = [centre_x, rest_y - hop + bob];
    let mut scale = if t < 2.0 { 0.5 + 0.25 * t } else { 1.0 };
    if let Some(target) = collector {
        let pull = COLLECT_TIME.min(left / 2.0);
        let from = left - pull;
        if t > from {
            let q = ((t - from) / pull).clamp(0.0, 1.0);
            let eased = q * q;
            centre = [centre[0] + (target[0] - centre[0]) * eased, centre[1] + (target[1] - centre[1]) * eased];
            scale *= 1.0 - 0.5 * q;
        }
    }
    let picture = Picture::Block(block);
    out.push(square(picture, whole(picture), centre, size * scale, 0.0, alpha));
}

/// Place: the block grows into the cell until the moment, overshoots on it, and puffs.
fn placed(run: &Run<'_>, keys: &LayerKeys<'_>, place: &Place, tick: f64, out: &mut Vec<Sprite>) {
    let Params::BlockPlace(p) = run.params else { return };
    let last = if run.end == i64::MAX { run.start } else { run.end - 1 };
    let block = value(keys.world_at(last), place.cell);
    if block == 0 || value(keys.world_at(run.start - 1), place.cell) == block {
        return;
    }
    // The moment: the first frame inside the clip where the cell holds it (its first frame, or a key after it).
    let moment = if value(keys.world_at(run.start), place.cell) == block {
        run.start
    } else {
        match keys.between(run.start, run.end).find(|(_, world)| value(*world, place.cell) == block) {
            Some((moment, _)) => moment,
            None => return,
        }
    };
    let side = place.side;
    let index = block as u32 - 1;
    let picture = Picture::Block(index);
    let centre = [place.corner[0] + side / 2.0, place.corner[1] + side / 2.0];
    let t = tick - moment as f64;
    let scale = if t < 0.0 {
        let span = (moment - run.start).max(1) as f64;
        let q = ((tick - run.start as f64) / span).clamp(0.0, 1.0);
        Some(PLACE_FROM + (1.0 - PLACE_FROM) * (1.0 - (1.0 - q) * (1.0 - q)))
    } else if t < 1.0 {
        Some(1.0 + 1.0 / 12.0)
    } else if t < 2.0 {
        Some(1.0 + 1.0 / 36.0)
    } else {
        None
    };
    if let Some(scale) = scale {
        // On a block below it grows up from where it rests, so it never floats; anywhere else from its middle.
        let rests = value(keys.world_at(moment), place.below) != 0;
        let at = if rests { [centre[0], place.corner[1] + side - side * scale / 2.0] } else { centre };
        out.push(square(picture, whole(picture), at, side * scale, 0.0, run.alpha));
    }
    if p.puff && (0.0..PUFF_LIFE).contains(&t) {
        let s = seed(run.clip, place.cell);
        let quarter = side / 4.0;
        let q = t / PUFF_LIFE;
        let fade = 1.0 - q;
        for n in 0..6u32 {
            let k = n as f64;
            // From along the lower edge, sliding out sideways and a little up, slowing down.
            let along = (k + 0.5) / 6.0;
            let dir = if along < 0.5 { -1.0 } else { 1.0 };
            let reach = side * (0.25 + 0.3 * hash(k, 4, s)) * (1.0 - (1.0 - q) * (1.0 - q));
            let x = place.corner[0] + along * side + dir * reach;
            let y = place.corner[1] + side - quarter * 0.3 - side * 0.12 * q * (0.5 + hash(k, 5, s));
            let column = (pcg(s ^ n) % 4) as f64;
            let rect = [column / 4.0, 0.75, (column + 1.0) / 4.0, 1.0];
            out.push(square(picture, rect, [x, y], quarter * 0.7 * (1.0 - 0.4 * q), 0.0, run.alpha * fade));
        }
    }
}

/// Whether a clip's target is the block layer `layer`.
pub fn targets(clip: &Clip, layer: &str) -> bool {
    matches!(clip.target, Target::Layer { layer: n } if super::parse::layer_number(layer) == Some(n))
}
