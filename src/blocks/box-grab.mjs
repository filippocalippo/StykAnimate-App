/**
 * A part of a box figure taken hold of with the depth key (D) and pulled (docs/BLOCKS.md, "Box figures" › In the interface):
 * the point of the part under the pointer follows the pointer. This module is the arithmetic of it, pure: where a point of a
 * part is drawn in another view, which point a press takes, and the views a drag goes through.
 *
 * A part has two ways to turn, each in whole views: its turn about its parent's upright axis and its tilt (docs/engine/boxes.md,
 * "Evaluation": `local = Ry(turn) · Rx(−tilt) · rest`); the whole figure has its facing and its body's lean. The engine says
 * where a part is seen from and how it is drawn (`getBoxPose`'s `orient` and `linear`, its `base`): a point `p` of the part is
 * drawn at `base + linear · (orient · (p − pivot)).xy`. Its swing, the figure's scale, mirror and roll are all in `linear`, which
 * a change of view keeps (the commands keep every swing), and its base does not move when its own view changes. So the view a
 * drag could give is a matrix product, without asking the engine:
 *
 *   orient' = A · Ry(Δturn) · B · Rx(−Δtilt) · Bᵀ · Aᵀ · orient
 *
 * with `A` the orientation of what the turn turns about (the part's parent, or the figure's root for its facing) and `B` the
 * tilting part's own turn (its tilt is made before it). Matrices are nine numbers, row by row, as getBoxPose gives them and
 * src/game-art/shapes-space.mjs keeps them.
 */
import {applyRotation, centreOf, cornersOf, invertRotation, multiplyRotation} from '../game-art/shapes-space.mjs';

const RADIANS = Math.PI / 180;
/** `Ry(degrees)`: a turn about the upright axis, the front toward the viewer's right. */
const turnMatrix = degrees => { const c = Math.cos(degrees * RADIANS), s = Math.sin(degrees * RADIANS); return [c, 0, s, 0, 1, 0, -s, 0, c]; };
/** `Rx(−degrees)`: a tilt that raises the front. */
const tiltMatrix = degrees => { const c = Math.cos(degrees * RADIANS), s = Math.sin(degrees * RADIANS); return [1, 0, 0, 0, c, s, 0, -s, c]; };
const product = (...matrices) => matrices.reduce((a, b) => multiplyRotation(a, b));
const minus = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
/** `linear · v.xy`: a point of the view (about the pivot) drawn on the stage, from `at`. */
const drawn = (linear, v, at = {x: 0, y: 0}) => ({x: at.x + linear[0] * v[0] + linear[1] * v[1], y: at.y + linear[2] * v[0] + linear[3] * v[1]});
const nine = value => Array.isArray(value) && value.length === 9 && value.every(Number.isFinite);
const four = value => Array.isArray(value) && value.length === 4 && value.every(Number.isFinite);
const point3 = value => Array.isArray(value) && value.length === 3 ? value.map(n => Number(n) || 0) : null;

/**
 * What a drag needs of the box figure `pose` describes (`getBoxPose`) and its definition `figure`, `null` when this build of the
 * engine does not say how its parts are drawn or the part has no box. `grab` is the segment id of the part a point of which is held
 * (for the whole figure its body, or a part at its root); `whole` turns the figure's facing, else `grab` turns about its parent;
 * `tilt` is the segment id of the part that tilts with it (the part itself, or for the whole figure its body when that is `grab`),
 * or null. Answers `{cubes, pivot, orient, linear, base, steps, place(turn, tilt, p), shows(turn, tilt, normal)}`: `place` is
 * where the point `p` of the grabbed part (texels of its model) is drawn with its turn and tilt that many views from where they
 * are, `{x, y}` scene units and `depth`, texels toward the viewer from its pivot; `shows` whether a face of the part whose outward
 * normal is `normal` (in its model) points at the viewer then, or is seen edge-on.
 */
export function grabFrame(pose, figure, {grab, whole = false, tilt = null}) {
  const part = pose?.parts?.find(entry => entry.segment === grab);
  const box = figure?.segments?.find(segment => Number(segment.segment_id) === grab)?._stykBox;
  const pivot = point3(box?.pivot);
  if (!part || !nine(part.orient) || !four(part.linear) || !part.base || !nine(pose.orient) || !pivot || !Array.isArray(box.cubes) || !box.cubes.length) return null;
  const parent = whole || part.parent == null ? null : pose.parts.find(entry => entry.segment === part.parent);
  const about = parent ? parent.orient : pose.orient;
  if (!nine(about)) return null;
  const tilting = tilt == null ? null : pose.parts.find(entry => entry.segment === tilt);
  const steps = Number(pose.steps) || 8, step = 360 / steps;
  const own = turnMatrix(Number(tilting?.view?.turnDegrees) || 0);
  // orient = A · B · (Bᵀ · Aᵀ · orient): what the turn and the tilt go between.
  const right = product(invertRotation(own), invertRotation(about), part.orient);
  // Turning the facing moves where a part at the root hangs (its pivot about the model's origin, drawn through the root's picture).
  const rootLinear = four(pose.linear) ? pose.linear : null;
  const hangs = whole && part.parent == null && rootLinear && pivot.some(Boolean);
  const cache = new Map();
  const orientAt = (turn, tilted) => {
    const key = `${turn},${tilted}`;
    let orient = cache.get(key);
    if (!orient) {
      if (cache.size > 256) cache.clear();
      orient = turn === 0 && tilted === 0 ? part.orient : product(about, turnMatrix(turn * step), own, tiltMatrix(tilted * step), right);
      cache.set(key, orient);
    }
    return orient;
  };
  const baseAt = turn => {
    if (!hangs || turn === 0) return part.base;
    // The root turned by the facing is `A · Ry(Δturn)`: the pivot drawn there instead of under `A`.
    return drawn(rootLinear, minus(applyRotation(product(about, turnMatrix(turn * step)), pivot), applyRotation(about, pivot)), part.base);
  };
  return {
    cubes: box.cubes, pivot, orient: part.orient, linear: part.linear, base: part.base, steps,
    place(turn, tilted, p) {
      const v = applyRotation(orientAt(turn, tilted), minus(p, pivot));
      return {...drawn(part.linear, v, baseAt(turn)), depth: v[2]};
    },
    shows: (turn, tilted, normal) => applyRotation(orientAt(turn, tilted), normal)[2] >= -1e-9 * Math.hypot(...normal),
  };
}

// ---- the point a press takes

/** A box's faces as a corner and the corners along its two edges (corner `i` is at the larger X when `i & 1`, Y `i & 2`, Z `i & 4`). */
const FACES = [[0, 2, 4], [1, 3, 5], [0, 1, 4], [2, 3, 6], [0, 1, 2], [4, 5, 6]];
/** Where along segment `a → b` (scene points) is nearest `p`, 0 to 1. */
const along = (a, b, p) => {
  const dx = b.x - a.x, dy = b.y - a.y, d = dx * dx + dy * dy;
  return d > 0 ? Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / d)) : 0;
};

/** The cubes a part is drawn by: its first layer (a second layer is drawn on the corners of the cube under it). */
function solidCubes(cubes) {
  const first = cubes.filter(cube => !(Number(cube.layer) >= 1));
  return (first.length ? first : cubes).filter(cube => point3(cube.origin) && point3(cube.size));
}
const cubeCorners = cube => cornersOf({...cube, origin: point3(cube.origin), size: point3(cube.size), pivot: point3(cube.pivot) ?? centreOf({origin: point3(cube.origin), size: point3(cube.size)})});

/**
 * The point of the part `frame` describes (`grabFrame`) that a press at `at` (scene units) takes hold of: on its faces that point
 * at the viewer, the nearest to `at` on the stage, and where several are under it the one nearest the viewer. `{point, normal}`
 * (texels of its model, and the outward normal of the face it is on), or null for a part without a face toward the viewer.
 */
export function grabPoint(frame, at) {
  let best = null;
  for (const cube of solidCubes(frame.cubes)) {
    const corners = cubeCorners(cube), middle = corners.reduce((sum, c) => sum.map((n, i) => n + c[i] / 8), [0, 0, 0]);
    const view = corners.map(c => applyRotation(frame.orient, minus(c, frame.pivot)));
    for (const [a, b, d] of FACES) {
      // The face's outward normal in the model, and whether it points at the viewer (not edge-on).
      let normal = cross(minus(corners[b], corners[a]), minus(corners[d], corners[a]));
      if (dot(normal, minus(corners[b].map((n, i) => (n + corners[d][i]) / 2), middle)) < 0) normal = normal.map(n => -n);
      if (!(applyRotation(frame.orient, normal)[2] > 1e-9 * Math.hypot(...normal))) continue;
      const e1 = minus(view[b], view[a]), e2 = minus(view[d], view[a]);
      const p = drawn(frame.linear, view[a], frame.base), q1 = drawn(frame.linear, e1), q2 = drawn(frame.linear, e2);
      const det = q1.x * q2.y - q1.y * q2.x;
      if (!(Math.abs(det) > 1e-12)) continue;
      const rx = at.x - p.x, ry = at.y - p.y;
      let u = (rx * q2.y - ry * q2.x) / det, w = (q1.x * ry - q1.y * rx) / det;
      if (!(u >= 0 && u <= 1 && w >= 0 && w <= 1)) {
        // Outside the face: the nearest point of its edges.
        const corner = (cu, cw) => ({x: p.x + q1.x * cu + q2.x * cw, y: p.y + q1.y * cu + q2.y * cw, u: cu, w: cw});
        let near = null;
        for (const [from, to] of [[corner(0, 0), corner(1, 0)], [corner(1, 0), corner(1, 1)], [corner(1, 1), corner(0, 1)], [corner(0, 1), corner(0, 0)]]) {
          const t = along(from, to, at), distance = Math.hypot(at.x - from.x - (to.x - from.x) * t, at.y - from.y - (to.y - from.y) * t);
          if (!near || distance < near.distance) near = {distance, u: from.u + (to.u - from.u) * t, w: from.w + (to.w - from.w) * t};
        }
        ({u, w} = near);
      }
      const distance = Math.hypot(at.x - p.x - q1.x * u - q2.x * w, at.y - p.y - q1.y * u - q2.y * w), depth = view[a][2] + e1[2] * u + e2[2] * w;
      if (!best || distance < best.distance - 1e-9 || (distance <= best.distance + 1e-9 && depth > best.depth)) {
        best = {distance, depth, normal, point: corners[a].map((n, i) => n + (corners[b][i] - n) * u + (corners[d][i] - n) * w)};
      }
    }
  }
  return best && {point: best.point, normal: best.normal};
}

/**
 * The point to hold the part `frame` describes by when the press is not on it (the figure's origin, or the stage beside a selected
 * figure): in front of the middle of its boxes by half their diagonal, as if it were a ball that size, so a drag sideways turns it
 * and one up or down tilts it as a hand on its front would. `{point, normal}`, the normal toward the viewer.
 */
export function frontPoint(frame) {
  const low = [Infinity, Infinity, Infinity], high = [-Infinity, -Infinity, -Infinity];
  for (const cube of solidCubes(frame.cubes)) for (const c of cubeCorners(cube)) for (let i = 0; i < 3; i++) { low[i] = Math.min(low[i], c[i]); high[i] = Math.max(high[i], c[i]); }
  // The viewer's direction in the model: the third row of its orientation.
  const toward = frame.orient.slice(6, 9);
  if (!(low[0] <= high[0])) return {point: frame.pivot, normal: toward};
  const middle = low.map((n, i) => (n + high[i]) / 2), radius = Math.hypot(...high.map((n, i) => n - low[i])) / 2;
  return {point: middle.map((n, i) => n + radius * toward[i]), normal: toward};
}

// ---- the views a drag goes through

/** A young drag (a flick) passes no more than a view on either axis. */
export const FLICK_MS = 180;
/** A flick shorter than this (screen pixels) turns nothing. */
const FLICK_PX = 6;
/** A way to turn that moves the point less than this (screen pixels a view) has no leverage: a drag never takes it. */
const LEVER_PX = 2;
/** How short a lever turns at full rate (screen pixels a radian): a shorter one turns slower, so a press near the axis of a turn
 * never spins it; no lever turns a part faster than a radian every twice this. */
const DAMP_PX = 8;
/** Two ways to turn that move the point within this cosine of each other move it alike: the one that moves it further takes the drag. */
const ALIKE = 0.8;
/** How far past half a view the drag must go before the view changes, either way, so a pointer resting between two never flickers. */
const HYSTERESIS = 0.2;
/** Views a pointer move may pass at most on each axis; the rest follow with the next moves. */
const WALK = 4;

/**
 * One turning drag (pure). `place(turn, tilt)` answers where the held point is drawn (`{x, y}` scene units) with the part `turn`
 * and `tilt` whole views from where the drag started; `shows(turn, tilt)` whether the held point is on a face toward the viewer
 * then; `at` is the press (scene units), `time` its time, `pixels` screen pixels a scene unit, `views` the views a full turn has,
 * `tilts` whether it may tilt.
 *
 * Each way the part can turn moves the held point some way on the screen at the press (a view either way: its lever there). A
 * drag along that way turns the part that way, the views following as the point would follow the pointer, and the two ways add
 * up: across a head seen from the front a drag sideways turns it and up tilts it, a diagonal one does both, and seen from the
 * side a drag up at the face raises it and at the back of the head lowers it. Two ways that move the point alike leave the drag
 * to the one that moves it further (over the top of a head seen from the side, forward nods it). A short lever turns more slowly
 * (a press near the axis of a turn hardly turns it), and a view is never walked into that turns the held point away from the
 * viewer, so a part turns as far as the point can follow and no further. The views come from the pointer's place, never from
 * how it got there: a pointer resting between two views keeps the one it has, and coming back brings the views back. A young drag
 * (a flick) passes no more than a view either way, and what it travels further is let go of; a flick too short to reach a view
 * still turns the one it went toward.
 * `move(x, y, time)` and `end(time)` answer `{turn, tilt}`, the views from the start.
 */
export function createGrabTracker({place, shows = () => true, at, time, pixels = 1, views = 8, tilts = true, flickMs = FLICK_MS}) {
  const scale = Math.max(1e-9, Math.abs(pixels)), radiansAView = 2 * Math.PI / (Number(views) || 8);
  const young = now => now - time < flickMs;
  // How a view either way moves the point at the press, screen pixels a view.
  const lever = (plus, less) => {
    const p = place(...plus), q = place(...less), x = (p.x - q.x) / 2 * scale, y = (p.y - q.y) / 2 * scale;
    return Math.hypot(x, y) > LEVER_PX ? {x, y} : {x: 0, y: 0};
  };
  const levers = {turn: lever([1, 0], [-1, 0]), tilt: tilts ? lever([0, 1], [0, -1]) : {x: 0, y: 0}};
  const size = v => Math.hypot(v.x, v.y);
  if (size(levers.turn) && size(levers.tilt) && Math.abs(levers.turn.x * levers.tilt.x + levers.turn.y * levers.tilt.y) / (size(levers.turn) * size(levers.tilt)) > ALIKE) {
    levers[size(levers.turn) < size(levers.tilt) ? 'turn' : 'tilt'] = {x: 0, y: 0};
  }
  // Views a screen pixel of drag along each lever: as the point would follow, damped for a short one.
  const damp = DAMP_PX * radiansAView;
  const rate = v => { const d = v.x * v.x + v.y * v.y + damp * damp; return {x: v.x / d, y: v.y / d}; };
  const rates = {turn: rate(levers.turn), tilt: rate(levers.tilt)};
  // The views as a continuous amount: `from` plus the rates times the pointer's move (screen pixels) since `origin`.
  let origin = {x: at.x, y: at.y}, from = {turn: 0, tilt: 0}, last = {x: at.x, y: at.y};
  const amount = (axis, point) => from[axis] + rates[axis].x * (point.x - origin.x) * scale + rates[axis].y * (point.y - origin.y) * scale;
  const view = {turn: 0, tilt: 0};
  /** The whole view `amount` rounds to from `current`, past half a view by the hysteresis either way. */
  const rounded = (value, current) => {
    let n = current;
    while (value > n + 0.5 + HYSTERESIS) n++;
    while (value < n - 0.5 - HYSTERESIS) n--;
    return n;
  };

  function follow(point, flick) {
    const goal = {turn: rounded(amount('turn', point), view.turn), tilt: rounded(amount('tilt', point), view.tilt)};
    let clamped = false;
    if (flick) for (const axis of ['turn', 'tilt']) if (Math.abs(goal[axis]) > 1) { goal[axis] = Math.sign(goal[axis]); clamped = true; }
    for (let walked = 0; walked < WALK && (view.turn !== goal.turn || view.tilt !== goal.tilt); walked++) {
      const dTurn = Math.sign(goal.turn - view.turn), dTilt = Math.sign(goal.tilt - view.tilt);
      // Both ways at once where the held point stays in sight, else either one alone; none: as far as the point can follow.
      const next = [[dTurn, dTilt], [dTurn, 0], [0, dTilt]].find(([a, b]) => (a || b) && shows(view.turn + a, view.tilt + b));
      if (!next) break;
      view.turn += next[0]; view.tilt += next[1];
    }
    // A flick passes no more than a view: what it travels further is let go of, so a slower drag goes on from here.
    if (clamped) { origin = {x: point.x, y: point.y}; from = {...view}; }
  }

  return {
    get turn() { return view.turn; },
    get tilt() { return view.tilt; },
    move(x, y, now) {
      last = {x, y};
      follow(last, young(now));
      return {...view};
    },
    end(now) {
      // A flick too short to reach a view still turns the one it went toward: the way it moved the furthest.
      const span = Math.hypot(last.x - at.x, last.y - at.y) * scale;
      if (view.turn === 0 && view.tilt === 0 && young(now) && span >= FLICK_PX) {
        const turn = amount('turn', last), tilt = amount('tilt', last), axis = Math.abs(turn) >= Math.abs(tilt) ? 'turn' : 'tilt', value = axis === 'turn' ? turn : tilt;
        const step = {turn: axis === 'turn' ? Math.sign(value) : 0, tilt: axis === 'tilt' ? Math.sign(value) : 0};
        if (Math.abs(value) > 0.05 && shows(step.turn, step.tilt)) Object.assign(view, step);
      }
      return {...view};
    },
  };
}
