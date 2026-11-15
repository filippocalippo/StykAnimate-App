/**
 * What a drag with the depth key held would turn, shown on the stage (docs/BLOCKS.md, "Box figures" › In the interface): the
 * part's outline, or the whole figure's bounds when the drag turns the whole figure, drawn on the overlay with the highlight
 * Build gives what the pointer is over (builder-fill.mjs `drawFillHighlight`, its preview: the selection blue, dashed, a light
 * tint over a part, the outline alone around a whole figure). Nothing else is drawn, and nothing while D is up.
 *
 * A part's outline comes from the engine's artwork pick, the one a press asks (docs/engine/boxes.md, "Picking"), so it is the
 * place where a press takes that part: from a point on the part, the distance along each of 24 rays at which the pick stops
 * finding it, to within a screen pixel. It is worked out once for a target, a revision of the document, a frame and a zoom
 * (about 170 picks, 5 ms on a desktop, only while D is held) and kept until one of them changes.
 */
import {drawFillHighlight} from '../builder-fill.mjs';

/** Rays an outline is measured along. */
const RAYS = 24;
/** How near the outline is to the pick's edge, in screen pixels. */
const PRECISION_PX = 1;

/**
 * The outline of the region where `inside(point)` holds, as seen from `seed` (a point inside it), in the same units: a point
 * on each of `rays` rays, where the region ends along it within `precision`, no further than `reach`. Each ray starts from
 * the distance the one before ended at, so a region the size of a part costs a handful of `inside` calls a ray. Pure.
 */
export function regionOutline(inside, seed, {reach, precision, rays = RAYS}) {
  const points = [];
  let last = Math.min(reach, precision * 8);
  for (let ray = 0; ray < rays; ray++) {
    const angle = ray * 2 * Math.PI / rays, dx = Math.cos(angle), dy = Math.sin(angle);
    const at = r => inside({x: seed.x + dx * r, y: seed.y + dy * r});
    let lo = 0, hi = Math.min(reach, last * 1.25 + precision);
    if (at(last * 0.8)) lo = last * 0.8;
    while (hi < reach && at(hi)) { lo = hi; hi = Math.min(reach, hi * 2); }
    if (hi >= reach && at(reach)) lo = reach;
    else while (hi - lo > precision) { const mid = (lo + hi) / 2; if (at(mid)) lo = mid; else hi = mid; }
    last = Math.max(lo, precision);
    points.push({x: seed.x + dx * lo, y: seed.y + dy * lo});
  }
  return points;
}

/**
 * The cue: `show(target)` with `{uid, joint, seed}` (`joint` -1: the whole figure; `seed` a scene point on the part, the
 * pointer, or null) or null, and `draw(ctx, project)` from the overlay's paint. `pickArtwork(point)` is the stage's artwork pick.
 */
export function createTurnCue({editor, pickArtwork, requestOverlayRender}) {
  let target = null, kept = null;

  /** The geometry the stage shows of the figure `uid`, or null. */
  function geometryOf(uid) {
    const slot = editor.evaluatedFrame?.objects?.findIndex(object => object.unique_id === uid) ?? -1;
    return slot >= 0 ? editor.geometry?.objects?.get(slot) ?? null : null;
  }
  /** The outline of the target in scene units, at `scale` screen pixels a unit, or null. */
  function outline(scale) {
    const g = geometryOf(target.uid), bounds = g?.bounds;
    if (!bounds || !(bounds.maxX >= bounds.minX)) return null;
    if (target.joint < 0) return [{x: bounds.minX, y: bounds.minY}, {x: bounds.maxX, y: bounds.minY}, {x: bounds.maxX, y: bounds.maxY}, {x: bounds.minX, y: bounds.maxY}];
    const inside = point => {
      const hit = pickArtwork(point);
      return hit?.uid === target.uid && (hit.parts ?? [hit.part]).includes(target.joint);
    };
    // The pointer is on the part; for a part chosen otherwise (the selection), a point along its segment that is on its faces.
    const segment = g.segments?.[target.joint], along = segment ? [0.5, 0.25, 0.75, 0.1, 0.9].map(t => ({x: segment.start.x + (segment.end.x - segment.start.x) * t,
      y: segment.start.y + (segment.end.y - segment.start.y) * t})) : [];
    const seed = [target.seed, ...along].find(point => point && inside(point));
    if (!seed) return null;
    const reach = Math.hypot(bounds.maxX - bounds.minX, bounds.maxY - bounds.minY) + 16 / scale;
    return regionOutline(inside, seed, {reach, precision: PRECISION_PX / scale});
  }

  return {
    show(next) {
      const same = next?.uid === target?.uid && next?.joint === target?.joint;
      target = next ? {...next} : null;
      if (!same) requestOverlayRender();
    },
    draw(ctx, project) {
      if (!target) return;
      const o = project({x: 0, y: 0}), u = project({x: 1, y: 0}), scale = Math.hypot(u.x - o.x, u.y - o.y) || 1;
      const key = `${target.uid}|${target.joint}|${editor.revision}|${editor.tick}|${scale.toFixed(4)}`;
      if (kept?.key !== key || kept.geometry !== editor.geometry) kept = {key, geometry: editor.geometry, points: outline(scale)};
      // A part takes the highlight's tint; a whole figure its outline alone: a tint over all of its bounds would cover the stage around it.
      drawFillHighlight(ctx, kept.points, project, {preview: true, fill: target.joint >= 0});
    },
  };
}
