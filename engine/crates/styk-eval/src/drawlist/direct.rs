//! Direct evaluation-to-drawlist fast path for plain 2D scenes.
//!
//! For frames whose figures are plain straight 2D line/circle skeletons without effects, movieclips,
//! rigs, polygons, outlines, translucency, or joins, this path evaluates each figure's joints in a
//! tiny reusable L1-resident scratch buffer and emits `Prim` records directly into the final
//! `DrawList` (with inline artboard culling when requested). It skips allocating the intermediate
//! `Frame` (~2,000 `Arc<Object>` + `Arc<[f64]>`), `Scene` (~42 MB of `Item`s and per-object
//! geometry vectors), `ObjectOut` vectors, and the post-encode culling pass, while producing a
//! `DrawList`, camera, and background bit-for-bit identical to `evaluate` → `geometry::build` →
//! `drawlist::encode_composed` → `cull_outside`.

use crate::assets::Assets;
use crate::doc::{Camera, Document, Figure, Object, Prim as SegPrim};
use crate::eval::{DirectNative, Frame, Prepared, color_tween, shortest, tween_background};
use crate::geometry::object_rgb;
use styk_draw::{
    DrawList, F_RING_FILL, Group, K_BOX, K_CAPSULE, K_DISC, K_RING, NO_LAYER, NO_PAINT, Pass, Prim,
    rgba8,
};

use super::{Out, background_from, box_reach, cull, prim};

/// Result of [`try_encode_prepared_direct`].
pub struct DirectEncoded {
    pub list: DrawList,
    pub camera: Option<Camera>,
    pub background: (u32, u32, f64),
}

#[inline]
fn fround(v: f64) -> f64 {
    (v as f32) as f64
}

/// Attempts to evaluate and encode `tick` directly into a [`DrawList`] without building a `Scene`.
/// Returns `None` if any feature in the document or frame requires the general scene/encoder pipeline.
pub fn try_encode_prepared_direct(
    prepared: &Prepared,
    assets: &Assets,
    tick: f64,
    hidden_uids: &[u32],
    background_override: Option<u32>,
    effects: bool,
    clip_to_canvas: bool,
) -> Option<DirectEncoded> {
    let doc = &prepared.doc;
    if effects && prepared.has_vfx {
        return None;
    }
    let interval = prepared.direct_native_at(tick)?;
    let (a, b_opt, t, camera, background, background_color) = match interval {
        DirectNative::Key(k) => {
            if effects && k.vfx.is_some() {
                return None;
            }
            (k, None, 0.0, k.camera, (k.background, k.background_b, k.background_mix), k.background_color)
        }
        DirectNative::Linear { a, b, t, duration } => {
            if effects && (a.vfx.is_some() || b.vfx.is_some()) {
                return None;
            }
            let camera = match (a.camera, b.camera) {
                (Some(ca), Some(cb)) => {
                    let motion_offset = (ca.motion_offset.is_some() || cb.motion_offset.is_some()).then(|| {
                        let ax = ca.motion_offset.map_or(0.0, |o| o[0]);
                        let ay = ca.motion_offset.map_or(0.0, |o| o[1]);
                        let bx = cb.motion_offset.map_or(0.0, |o| o[0]);
                        let by = cb.motion_offset.map_or(0.0, |o| o[1]);
                        [ax + (bx - ax) * t, ay + (by - ay) * t]
                    });
                    Some(Camera {
                        x: ca.x + (cb.x - ca.x) * t,
                        y: ca.y + (cb.y - ca.y) * t,
                        scale: ca.scale + (cb.scale - ca.scale) * t,
                        angle: ca.angle + shortest(cb.angle - ca.angle) * t,
                        is_default: false,
                        motion_offset,
                    })
                }
                _ => a.camera,
            };
            let bg = tween_background(a, b, duration, t);
            (a, Some(b), t, camera, bg, a.background_color)
        }
    };

    // Layer order / depth sort: skip the fast path if objects reorder across multiple layers or z_index.
    let layers = doc.layers.as_deref();
    if layers.is_some_and(|l| l.order.len() >= 2) {
        return None;
    }
    let hidden_layers = layers.filter(|l| !l.hidden.is_empty());

    // Pre-validate every object in draw_order and estimate primitive count.
    let count = a.objects.len();
    let mut placed = vec![false; count];
    let mut prim_estimate = 1usize;
    let mut max_segs = 0usize;
    for &slot_u32 in &a.draw_order {
        let slot = slot_u32 as usize;
        if slot >= count || placed[slot] {
            continue;
        }
        placed[slot] = true;
        let o = &a.objects[slot];
        if o.z_index != 0.0
            || o.transparency != 0.0
            || o.join.is_some()
            || o.ik.is_some()
            || o.spatial.is_some()
            || o.color_transition.is_some()
            || o.vfx.is_some()
            || o.vfx_connected.is_some()
            || o.bends.is_some()
            || o.figure_override.is_some()
            || o.sticknodes_shapes.is_some()
            || o.sticknodes_sprite.is_some()
            || !o.root[0].is_finite()
            || !o.root[1].is_finite()
            || !o.scale.is_finite()
        {
            return None;
        }
        let Some(fig) = doc.figure(o.figure) else { continue };
        if !fig.is_direct_drawable() {
            return None;
        }
        let n = fig.segments.len();
        if o.angles.len() != n {
            return None;
        }
        if let Some(b) = b_opt
            && let Some(next) = b.object_near(o.uid, slot).filter(|x| x.figure == o.figure)
        {
            if next.transparency != 0.0
                || next.ik.is_some()
                || next.spatial.is_some()
                || next.vfx.is_some()
                || next.vfx_connected.is_some()
                || next.bends.is_some()
                || next.angles.len() != n
                || !next.root[0].is_finite()
                || !next.root[1].is_finite()
                || !next.scale.is_finite()
            {
                return None;
            }
        }
        prim_estimate += n;
        if n > max_segs {
            max_segs = n;
        }
    }

    // Background fills/gradients/images (reuses the exact `background_from` encoder).
    let mut root = Out::with_room(2);
    background_from(doc, assets, background, background_color, background_override, &mut root);
    let background_prims = root.prims.len() as u32;
    let mut group_bounds = root.bounds;
    let mut prims = Vec::with_capacity(prim_estimate + root.prims.len());
    prims.extend_from_slice(&root.prims);

    let cull_rects = if clip_to_canvas {
        cull::cull_rects(doc, camera.as_ref())
    } else {
        None
    };

    // Tiny L1-cache-resident scratch buffers reused across every figure in the frame.
    let mut ends: Vec<[f64; 2]> = Vec::with_capacity(max_segs);
    let mut tween_angles: Vec<f64> = Vec::with_capacity(max_segs);
    placed.fill(false);

    for &slot_u32 in &a.draw_order {
        let slot = slot_u32 as usize;
        if slot >= count || placed[slot] {
            continue;
        }
        placed[slot] = true;
        let o = &a.objects[slot];
        if (!hidden_uids.is_empty() && hidden_uids.contains(&o.uid))
            || hidden_layers.is_some_and(|l| {
                let layer = l.layer_of(o.uid);
                l.hidden.iter().any(|h| h == layer)
            })
        {
            continue;
        }
        let Some(fig) = doc.figure(o.figure) else { continue };
        let next = b_opt.and_then(|b| b.object_near(o.uid, slot).filter(|x| x.figure == o.figure));
        if !encode_direct_object(
            doc.version,
            fig,
            o,
            next.map(|x| &**x),
            t,
            cull_rects,
            &mut ends,
            &mut tween_angles,
            &mut group_bounds,
            &mut prims,
        ) {
            return None;
        }
    }

    let total = prims.len() as u32;
    let list = DrawList {
        composited_export: false,
        prims,
        paints: root.paints,
        points: root.points,
        groups: vec![Group {
            parent: 0,
            depth: 0,
            opacity: 1.0,
            bounds: group_bounds,
            layer: NO_LAYER,
        }],
        passes: vec![Pass { depth: 0, start: 0, end: total }],
        background_prims,
        layers: Vec::new(),
        materials: 0,
        reduced_effects: Vec::new(),
        glyphs: root.glyphs,
        blocks: Vec::new(),
    };
    Some(DirectEncoded { list, camera, background })
}

/// Attempts to encode an already-evaluated [`Frame`] directly into a [`DrawList`] without building
/// a [`crate::geometry::Scene`]. Handles multi-layer sheets, authored pose tracks, auto-easing,
/// follow cameras, camera motion, property channels, and `z_index`-sorted scenes as long as every
/// drawn figure is a plain straight 2D skeleton without effects, movieclips, rigs, joins, or
/// translucency.
pub fn try_encode_frame_direct(
    doc: &Document,
    assets: &Assets,
    frame: &Frame,
    hidden_uids: &[u32],
    background_override: Option<u32>,
    effects: bool,
    clip_to_canvas: bool,
) -> Option<DrawList> {
    // A timeline filter can require composited export even when it produces no
    // visible stack. Let the scene encoder check which affected items are shown.
    if effects && (frame.vfx.is_some() || frame.export_vfx.contains(&true)) {
        return None;
    }
    let hidden_layers = doc.layers.as_deref().filter(|l| !l.hidden.is_empty());

    let count = frame.objects.len();
    let mut placed = vec![false; count];
    let mut prim_estimate = 1usize;
    let mut max_segs = 0usize;
    for &slot_u32 in &frame.draw_order {
        let slot = slot_u32 as usize;
        if slot >= count || placed[slot] {
            continue;
        }
        placed[slot] = true;
        let o = &frame.objects[slot];
        if o.transparency != 0.0
            || o.join.is_some()
            || o.ik.is_some()
            || o.spatial.is_some()
            || o.color_transition.is_some()
            || o.vfx.is_some()
            || o.vfx_connected.is_some()
            || o.bends.is_some()
            || o.figure_override.is_some()
            || o.sticknodes_shapes.is_some()
            || o.sticknodes_sprite.is_some()
            || !o.root[0].is_finite()
            || !o.root[1].is_finite()
            || !o.scale.is_finite()
        {
            return None;
        }
        let Some(fig) = doc.figure(o.figure) else { continue };
        if !fig.is_direct_drawable() {
            return None;
        }
        let n = fig.segments.len();
        if o.angles.len() != n {
            return None;
        }
        prim_estimate += n;
        if n > max_segs {
            max_segs = n;
        }
    }

    let background = (frame.background, frame.background_b, frame.background_mix);
    let mut root = Out::with_room(2);
    background_from(doc, assets, background, frame.background_color, background_override, &mut root);
    let background_prims = root.prims.len() as u32;
    let mut group_bounds = root.bounds;
    let mut prims = Vec::with_capacity(prim_estimate + root.prims.len());
    prims.extend_from_slice(&root.prims);

    let cull_rects = if clip_to_canvas {
        cull::cull_rects(doc, frame.camera.as_ref())
    } else {
        None
    };

    let mut ends: Vec<[f64; 2]> = Vec::with_capacity(max_segs);
    let mut tween_angles: Vec<f64> = Vec::new();
    placed.fill(false);

    for &slot_u32 in &frame.draw_order {
        let slot = slot_u32 as usize;
        if slot >= count || placed[slot] {
            continue;
        }
        placed[slot] = true;
        let o = &frame.objects[slot];
        if (!hidden_uids.is_empty() && hidden_uids.contains(&o.uid))
            || hidden_layers.is_some_and(|l| {
                let layer = l.layer_of(o.uid);
                l.hidden.iter().any(|h| h == layer)
            })
        {
            continue;
        }
        let Some(fig) = doc.figure(o.figure) else { continue };
        if !encode_direct_object(
            doc.version,
            fig,
            o,
            None,
            0.0,
            cull_rects,
            &mut ends,
            &mut tween_angles,
            &mut group_bounds,
            &mut prims,
        ) {
            return None;
        }
    }

    let total = prims.len() as u32;
    Some(DrawList {
        composited_export: false,
        prims,
        paints: root.paints,
        points: root.points,
        groups: vec![Group {
            parent: 0,
            depth: 0,
            opacity: 1.0,
            bounds: group_bounds,
            layer: NO_LAYER,
        }],
        passes: vec![Pass { depth: 0, start: 0, end: total }],
        background_prims,
        layers: Vec::new(),
        materials: 0,
        reduced_effects: Vec::new(),
        glyphs: root.glyphs,
        blocks: Vec::new(),
    })
}

#[allow(clippy::too_many_arguments)]
fn encode_direct_object(
    version: u32,
    fig: &Figure,
    o: &Object,
    next: Option<&Object>,
    t: f64,
    cull_rects: Option<([f64; 4], [f64; 4])>,
    ends: &mut Vec<[f64; 2]>,
    tween_angles: &mut Vec<f64>,
    group_bounds: &mut [f32; 4],
    prims: &mut Vec<Prim>,
) -> bool {
    let n = fig.segments.len();
    let segs = &fig.segments[..n];
    let parents = &fig.plan.parent[..n];
    let all_visible = fig.plan.all_visible;
    let black_override = version < 5 && !fig.segment_colors;

    let (root, scale, color, angles_slice): ([f64; 2], f64, u32, &[f64]) = match next {
        None => (o.root, o.scale, o.color, &o.angles),
        Some(next) => {
            let root = [
                o.root[0] + (next.root[0] - o.root[0]) * t,
                o.root[1] + (next.root[1] - o.root[1]) * t,
            ];
            let scale = o.scale + (next.scale - o.scale) * t;
            let color = color_tween(o.color, next.color, t);
            tween_angles.clear();
            tween_angles.resize(n, 0.0);
            let oa = &o.angles[..n];
            let nb = &next.angles[..n];
            let ta = &mut tween_angles[..n];
            if fig.plan.index_is_topological {
                for i in 0..n {
                    let parent = parents[i];
                    if parent == u32::MAX {
                        let a = oa[i];
                        let b = nb[i];
                        ta[i] = a + shortest(b - a) * t;
                    } else {
                        let p = parent as usize;
                        let pbend = segs[p].bend;
                        let a = oa[i] - (oa[p] + pbend);
                        let b = nb[i] - (nb[p] + pbend);
                        let rel = a + shortest(b - a) * t;
                        ta[i] = ta[p] + pbend + rel;
                    }
                }
            } else {
                for &i_u32 in &fig.plan.order {
                    let i = i_u32 as usize;
                    let parent = parents[i];
                    if parent == u32::MAX {
                        let a = oa[i];
                        let b = nb[i];
                        ta[i] = a + shortest(b - a) * t;
                    } else {
                        let p = parent as usize;
                        let pbend = segs[p].bend;
                        let a = oa[i] - (oa[p] + pbend);
                        let b = nb[i] - (nb[p] + pbend);
                        let rel = a + shortest(b - a) * t;
                        ta[i] = ta[p] + pbend + rel;
                    }
                }
            }
            (root, scale, color, tween_angles.as_slice())
        }
    };

    let abs_scale = scale.abs();
    let has_override = color >> 24 != 0;
    let o_lens = o.lengths.as_deref();
    let n_lens = next.and_then(|x| x.lengths.as_deref());
    let has_lens = o_lens.is_some() || n_lens.is_some();

    ends.clear();
    ends.resize(n, [0.0, 0.0]);

    let posed_length_at = |i: usize| -> f64 {
        let seg = &segs[i];
        if !has_lens {
            seg.length
        } else if let Some(next_obj) = next {
            let a = o_lens.map_or(seg.length, |l| l.get(i).copied().unwrap_or(f64::NAN));
            let b = next_obj.lengths.as_deref().map_or(seg.length, |l| l.get(i).copied().unwrap_or(f64::NAN));
            a + (b - a) * t
        } else {
            o_lens.map_or(seg.length, |l| l.get(i).copied().unwrap_or(seg.length))
        }
    };

    let ends = &mut ends[..n];
    let angles = &angles_slice[..n];
    let precomputed_ends = !fig.plan.index_is_topological;
    if precomputed_ends {
        for &i_u32 in &fig.plan.order {
            let i = i_u32 as usize;
            let parent = parents[i];
            let start = if parent == u32::MAX { root } else { ends[parent as usize] };
            let angle = angles[i];
            let length = posed_length_at(i) * scale;
            if !angle.is_finite() || !length.is_finite() {
                return false;
            }
            let (sin, cos) = angle.sin_cos();
            ends[i] = [fround(start[0] + length * cos), fround(start[1] + length * sin)];
        }
    }

    for i in 0..n {
        let seg = &segs[i];
        let parent = parents[i];
        let start = if parent == u32::MAX { root } else { ends[parent as usize] };
        let length = posed_length_at(i) * scale;
        let end = if precomputed_ends {
            ends[i]
        } else {
            let angle = angles[i];
            if !angle.is_finite() || !length.is_finite() {
                return false;
            }
            let (sin, cos) = angle.sin_cos();
            let e = [fround(start[0] + length * cos), fround(start[1] + length * sin)];
            ends[i] = e;
            e
        };
        if !all_visible && !seg.visible {
            continue;
        }

        let thickness = seg.thickness * abs_scale;
        let rgb = if black_override {
            if (color as i32) < 0 {
                [0, 0, 0]
            } else {
                [(color & 255) as u8, (color >> 8 & 255) as u8, (color >> 16 & 255) as u8]
            }
        } else if has_override {
            object_rgb(seg.rgb, color, None)
        } else {
            seg.rgb
        };

        match seg.prim {
            SegPrim::Line | SegPrim::SquareLine => {
                if thickness <= 0.0 {
                    continue;
                }
                let hw = thickness * 0.5;
                let square = seg.prim == SegPrim::SquareLine;
                let pad = if square { box_reach(hw) } else { hw };
                grow_bounds(
                    group_bounds,
                    start[0].min(end[0]) - pad,
                    start[1].min(end[1]) - pad,
                    start[0].max(end[0]) + pad,
                    start[1].max(end[1]) + pad,
                );
                let kind = if square { K_BOX } else { K_CAPSULE };
                let p = prim(
                    kind,
                    rgba8(rgb, seg.alpha),
                    NO_PAINT,
                    [start[0], start[1], end[0], end[1]],
                    [hw, 0.0, 0.0, 0.0],
                    [0.0; 4],
                );
                if cull_rects.is_none_or(|(seen, plain)| cull::prim_kept(&p, seen, plain)) {
                    prims.push(p);
                }
            }
            SegPrim::Circle | SegPrim::CircleFill | SegPrim::CircleClear => {
                let abs_len = length.abs();
                let filled = seg.prim == SegPrim::CircleFill || thickness >= abs_len;
                let radius = (abs_len + if filled { thickness } else { 0.0 }) * 0.5;
                if radius == 0.0 {
                    continue;
                }
                let cx = (start[0] + end[0]) * 0.5;
                let cy = (start[1] + end[1]) * 0.5;
                let col = rgba8(rgb, seg.alpha);
                if filled {
                    grow_bounds(group_bounds, cx - radius, cy - radius, cx + radius, cy + radius);
                    let p = prim(K_DISC, col, NO_PAINT, [cx, cy, radius, 0.0], [0.0; 4], [0.0; 4]);
                    if cull_rects.is_none_or(|(seen, plain)| cull::prim_kept(&p, seen, plain)) {
                        prims.push(p);
                    }
                    continue;
                }
                let hw = thickness * 0.5;
                let outer = radius + hw.max(0.0);
                let p = if seg.prim == SegPrim::Circle {
                    let fill = rgba8([255, 255, 255], seg.alpha);
                    if thickness > 0.0 {
                        prim(
                            K_RING | F_RING_FILL,
                            col,
                            NO_PAINT,
                            [cx, cy, radius, hw],
                            [f32::from_bits(fill) as f64, 0.0, 0.0, 0.0],
                            [0.0; 4],
                        )
                    } else {
                        prim(K_DISC, fill, NO_PAINT, [cx, cy, radius, 0.0], [0.0; 4], [0.0; 4])
                    }
                } else if thickness > 0.0 {
                    prim(K_RING, col, NO_PAINT, [cx, cy, radius, hw], [0.0; 4], [0.0; 4])
                } else {
                    continue;
                };
                grow_bounds(group_bounds, cx - outer, cy - outer, cx + outer, cy + outer);
                if cull_rects.is_none_or(|(seen, plain)| cull::prim_kept(&p, seen, plain)) {
                    prims.push(p);
                }
            }
            SegPrim::Image | SegPrim::Text => return false,
        }
    }
    true
}

#[inline]
fn grow_bounds(bounds: &mut [f32; 4], x0: f64, y0: f64, x1: f64, y1: f64) {
    bounds[0] = bounds[0].min(x0 as f32);
    bounds[1] = bounds[1].min(y0 as f32);
    bounds[2] = bounds[2].max(x1 as f32);
    bounds[3] = bounds[3].max(y1 as f32);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;
    use crate::drawlist::{Overrides, cull_outside, encode_composed};
    use crate::geometry::build;
    use styk_doc::json;

    fn sample_doc() -> Document {
        // Synthetic 2-keyframe plain document exercising Line, SquareLine, Circle, CircleFill,
        // CircleClear, color override, scale, lengths, and offscreen culling.
        let text = r#"{
            "version": 5, "canvas_width": 640, "canvas_height": 480, "fps": 24,
            "auto_easing": false, "backgrounds": [],
            "figure_types": [{
                "figure_type_id": 1, "name": "Test",
                "segments": [
                    {"segment_id": 1, "parent_id": 0, "length": 40, "angle_rad": 0, "thickness": 6, "bend_rad": 0, "primitive_code": 0, "color_rgb": [200, 40, 30], "visible": true, "z_order": 1},
                    {"segment_id": 2, "parent_id": 1, "length": 35, "angle_rad": 0.5, "thickness": 5, "bend_rad": 0, "primitive_code": 6, "color_rgb": [40, 120, 200], "visible": true, "z_order": 2},
                    {"segment_id": 3, "parent_id": 2, "length": 24, "angle_rad": 0.2, "thickness": 4, "bend_rad": 0, "primitive_code": 1, "color_rgb": [20, 20, 20], "visible": true, "z_order": 3},
                    {"segment_id": 4, "parent_id": 2, "length": 18, "angle_rad": -0.4, "thickness": 3, "bend_rad": 0, "primitive_code": 3, "color_rgb": [60, 180, 90], "visible": true, "z_order": 4},
                    {"segment_id": 5, "parent_id": 2, "length": 26, "angle_rad": 1.1, "thickness": 2, "bend_rad": 0, "primitive_code": 4, "color_rgb": [150, 80, 190], "visible": true, "z_order": 5}
                ],
                "polyfills": [], "image_assets": [], "text_assets": []
            }],
            "keyframes": [
                {
                    "duration_raw": 4, "background_id": 0, "background_id_b": 0, "background_mix": 0,
                    "camera": {"is_default": true, "x": 0, "y": 0, "scale": 1, "angle_rad": 0},
                    "objects": [
                        {"object_slot": 0, "unique_id": 1, "figure_type_id": 1, "root_x": 200, "root_y": 240, "scale": 1, "color_override_raw": 0, "field28": 0, "angles": [0.1, 0.5, 0.8, -0.3, 1.2], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null},
                        {"object_slot": 1, "unique_id": 2, "figure_type_id": 1, "root_x": 5000, "root_y": 5000, "scale": 1.5, "color_override_raw": 2147549184, "field28": 0, "angles": [0.4, -0.2, 0.1, 0.6, -0.5], "len_flag": 1, "lengths": [45, 30, 20, 15, 22], "bend_flag": 0, "bends": [], "join": null}
                    ],
                    "object_draw_order": [0, 1]
                },
                {
                    "duration_raw": 1, "background_id": 0, "background_id_b": 0, "background_mix": 0,
                    "camera": {"is_default": true, "x": 0, "y": 0, "scale": 1, "angle_rad": 0},
                    "objects": [
                        {"object_slot": 0, "unique_id": 1, "figure_type_id": 1, "root_x": 320, "root_y": 190, "scale": 1.25, "color_override_raw": 0, "field28": 0, "angles": [0.9, -0.6, 1.5, 0.4, -0.7], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null},
                        {"object_slot": 1, "unique_id": 2, "figure_type_id": 1, "root_x": 5100, "root_y": 4900, "scale": 1.2, "color_override_raw": 4278255360, "field28": 0, "angles": [-0.3, 0.8, -0.4, 1.1, 0.2], "len_flag": 1, "lengths": [38, 42, 24, 18, 28], "bend_flag": 0, "bends": [], "join": null}
                    ],
                    "object_draw_order": [0, 1]
                }
            ]
        }"#;
        let value = json::parse(text.as_bytes()).unwrap();
        crate::load::Loader::default().document(&value, "").unwrap()
    }

    #[test]
    fn direct_encoding_matches_general_pipeline_bit_for_bit() {
        let doc = sample_doc();
        let assets = Assets::build(&doc);
        let prepared = crate::prepare(doc);
        for &clip in &[false, true] {
            for hidden_uids in [&[][..], &[1u32][..]] {
                for &tick in &[0.0, 1.0, 2.0, 3.0, 4.0] {
                    let direct = try_encode_prepared_direct(&prepared, &assets, tick, hidden_uids, None, true, clip)
                        .expect("plain document uses direct fast path");
                    let frame = prepared.evaluate(tick);
                    let scene = build(&prepared.doc, &frame);
                    let hidden: Vec<bool> = frame.objects.iter().map(|o| hidden_uids.contains(&o.uid)).collect();
                    let overrides = Overrides { hidden: &hidden, ..Default::default() };
                    let mut general = encode_composed(&prepared.doc, &assets, &scene, &overrides, &[], None);
                    if clip {
                        cull_outside(&mut general, &prepared.doc, scene.camera.as_ref());
                    }
                    assert_eq!(direct.camera, scene.camera, "camera@{tick} clip={clip}");
                    assert_eq!(direct.background, scene.background, "bg@{tick} clip={clip}");
                    assert_eq!(format!("{:?}", direct.list), format!("{:?}", general), "list@{tick} clip={clip} hidden={hidden_uids:?}");
                }
            }
        }
    }

    #[test]
    fn direct_encoding_handles_multi_limb_and_non_topological_segment_order() {
        // Multi-limb figure (BFS order != 0..n) + a second figure where a child appears before its parent.
        let text = r#"{
            "version": 5, "canvas_width": 640, "canvas_height": 480, "fps": 24,
            "auto_easing": false, "backgrounds": [],
            "figure_types": [
                {
                    "figure_type_id": 1, "name": "MultiLimb",
                    "segments": [
                        {"segment_id": 1, "parent_id": 0, "length": 30, "angle_rad": 0, "thickness": 5, "bend_rad": 0, "primitive_code": 0, "color_rgb": [200, 50, 50], "visible": true, "z_order": 1},
                        {"segment_id": 2, "parent_id": 1, "length": 25, "angle_rad": 0, "thickness": 4, "bend_rad": 0, "primitive_code": 0, "color_rgb": [200, 50, 50], "visible": true, "z_order": 2},
                        {"segment_id": 3, "parent_id": 0, "length": 28, "angle_rad": 0, "thickness": 5, "bend_rad": 0, "primitive_code": 0, "color_rgb": [50, 120, 200], "visible": true, "z_order": 3},
                        {"segment_id": 4, "parent_id": 3, "length": 20, "angle_rad": 0, "thickness": 4, "bend_rad": 0, "primitive_code": 1, "color_rgb": [50, 120, 200], "visible": true, "z_order": 4}
                    ],
                    "polyfills": [], "image_assets": [], "text_assets": []
                },
                {
                    "figure_type_id": 2, "name": "ReversedOrder",
                    "segments": [
                        {"segment_id": 2, "parent_id": 1, "length": 22, "angle_rad": 0, "thickness": 4, "bend_rad": 0, "primitive_code": 0, "color_rgb": [40, 180, 90], "visible": true, "z_order": 1},
                        {"segment_id": 1, "parent_id": 0, "length": 30, "angle_rad": 0, "thickness": 5, "bend_rad": 0, "primitive_code": 0, "color_rgb": [40, 180, 90], "visible": true, "z_order": 2}
                    ],
                    "polyfills": [], "image_assets": [], "text_assets": []
                }
            ],
            "keyframes": [
                {
                    "duration_raw": 4, "background_id": 0, "background_id_b": 0, "background_mix": 0,
                    "camera": {"is_default": true, "x": 0, "y": 0, "scale": 1, "angle_rad": 0},
                    "objects": [
                        {"object_slot": 0, "unique_id": 1, "figure_type_id": 1, "root_x": 200, "root_y": 240, "scale": 1, "color_override_raw": 0, "field28": 0, "angles": [0.2, 0.7, -0.5, -1.1], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null},
                        {"object_slot": 1, "unique_id": 2, "figure_type_id": 2, "root_x": 380, "root_y": 220, "scale": 1, "color_override_raw": 0, "field28": 0, "angles": [0.9, -0.3], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null}
                    ],
                    "object_draw_order": [0, 1]
                },
                {
                    "duration_raw": 1, "background_id": 0, "background_id_b": 0, "background_mix": 0,
                    "camera": {"is_default": true, "x": 0, "y": 0, "scale": 1, "angle_rad": 0},
                    "objects": [
                        {"object_slot": 0, "unique_id": 1, "figure_type_id": 1, "root_x": 260, "root_y": 210, "scale": 1, "color_override_raw": 0, "field28": 0, "angles": [0.8, -0.2, 0.4, 0.9], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null},
                        {"object_slot": 1, "unique_id": 2, "figure_type_id": 2, "root_x": 420, "root_y": 250, "scale": 1, "color_override_raw": 0, "field28": 0, "angles": [-0.4, 0.6], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null}
                    ],
                    "object_draw_order": [0, 1]
                }
            ]
        }"#;
        let value = json::parse(text.as_bytes()).unwrap();
        let doc = crate::load::Loader::default().document(&value, "").unwrap();
        assert!(!doc.figure(1).unwrap().plan.order_is_identity);
        assert!(doc.figure(1).unwrap().plan.index_is_topological);
        assert!(!doc.figure(2).unwrap().plan.index_is_topological);
        assert!(doc.figure(1).unwrap().is_direct_drawable());
        assert!(doc.figure(2).unwrap().is_direct_drawable());
        let assets = Assets::build(&doc);
        let prepared = crate::prepare(doc);
        for &tick in &[0.0, 1.0, 2.0, 3.0, 4.0] {
            let direct = try_encode_prepared_direct(&prepared, &assets, tick, &[], None, true, true)
                .expect("multi-limb and non-topological plain figures use direct path");
            let frame = prepared.evaluate(tick);
            let scene = build(&prepared.doc, &frame);
            let mut general = encode_composed(&prepared.doc, &assets, &scene, &Overrides::default(), &[], None);
            cull_outside(&mut general, &prepared.doc, scene.camera.as_ref());
            assert_eq!(format!("{:?}", direct.list), format!("{:?}", general), "multi-limb@{tick}");
        }
    }

    #[test]
    fn direct_encoding_handles_layer_sheet_and_frame_fallback() {
        // Document with a single-layer exposure sheet referencing imported native SourceTicks
        // (matching how Editor opens every project when `layerTimeline: true`).
        let text = r#"{
            "version": 5, "canvas_width": 640, "canvas_height": 480, "fps": 24,
            "auto_easing": false, "backgrounds": [],
            "figure_types": [{
                "figure_type_id": 1, "name": "Limb",
                "segments": [
                    {"segment_id": 1, "parent_id": 0, "length": 30, "angle_rad": 0, "thickness": 5, "bend_rad": 0, "primitive_code": 0, "color_rgb": [200, 50, 50], "visible": true, "z_order": 1},
                    {"segment_id": 2, "parent_id": 1, "length": 25, "angle_rad": 0, "thickness": 4, "bend_rad": 0, "primitive_code": 1, "color_rgb": [50, 120, 200], "visible": true, "z_order": 2}
                ],
                "polyfills": [], "image_assets": [], "text_assets": []
            }],
            "keyframes": [
                {
                    "duration_raw": 4, "background_id": 0, "background_id_b": 0, "background_mix": 0,
                    "camera": {"is_default": true, "x": 0, "y": 0, "scale": 1, "angle_rad": 0},
                    "objects": [
                        {"object_slot": 0, "unique_id": 1, "figure_type_id": 1, "root_x": 180, "root_y": 240, "scale": 1, "color_override_raw": 0, "field28": 0, "angles": [0.1, 0.5], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null}
                    ],
                    "object_draw_order": [0]
                },
                {
                    "duration_raw": 1, "background_id": 0, "background_id_b": 0, "background_mix": 0,
                    "camera": {"is_default": true, "x": 0, "y": 0, "scale": 1, "angle_rad": 0},
                    "objects": [
                        {"object_slot": 0, "unique_id": 1, "figure_type_id": 1, "root_x": 340, "root_y": 190, "scale": 1.2, "color_override_raw": 0, "field28": 0, "angles": [0.9, -0.4], "len_flag": 0, "lengths": [], "bend_flag": 0, "bends": [], "join": null}
                    ],
                    "object_draw_order": [0]
                }
            ],
            "_styk": {
                "layers": {
                    "order": ["layer-1"],
                    "defaultLayerId": "layer-1",
                    "byId": {"layer-1": {"id": "layer-1", "name": "Layer 1", "visible": true}},
                    "assignments": {"1": "layer-1"}
                },
                "layerSheet": {
                    "duration": 5,
                    "tracks": {
                        "scene": {"end": 5, "keys": [{"tick": 0, "sourceTick": 0}, {"tick": 4, "sourceTick": 4}]},
                        "camera": {"end": 5, "keys": [{"tick": 0, "sourceTick": 0}, {"tick": 4, "sourceTick": 4}]},
                        "layer-1": {"end": 5, "keys": [{"tick": 0, "sourceTick": 0}, {"tick": 4, "sourceTick": 4}]}
                    }
                }
            }
        }"#;
        let value = json::parse(text.as_bytes()).unwrap();
        let doc = crate::load::Loader::default().document(&value, "").unwrap();
        assert!(doc.sheet.is_some());
        let assets = Assets::build(&doc);
        let prepared = crate::prepare(doc);
        for &tick in &[0.0, 1.0, 2.0, 3.0, 4.0] {
            let direct = try_encode_prepared_direct(&prepared, &assets, tick, &[], None, true, true)
                .expect("single-layer SourceTick sheet uses prepared direct fast path");
            let frame = prepared.evaluate(tick);
            let frame_direct = try_encode_frame_direct(&prepared.doc, &assets, &frame, &[], None, true, true)
                .expect("evaluated frame uses frame direct fast path");
            let scene = build(&prepared.doc, &frame);
            let mut general = encode_composed(&prepared.doc, &assets, &scene, &Overrides::default(), &[], None);
            cull_outside(&mut general, &prepared.doc, scene.camera.as_ref());
            assert_eq!(direct.camera, scene.camera, "sheet camera@{tick}");
            assert_eq!(direct.background, scene.background, "sheet bg@{tick}");
            assert_eq!(format!("{:?}", direct.list), format!("{:?}", general), "sheet prepared-direct@{tick}");
            assert_eq!(format!("{:?}", frame_direct), format!("{:?}", general), "sheet frame-direct@{tick}");
        }
    }
}
