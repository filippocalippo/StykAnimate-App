/** The rig pass (docs/GAME-ART.md, Shapes, "The rig"): the parts of a converted shape, as the game's skeleton has them, made
 * a rig a person poses without thinking (docs/BLOCKS.md, "A model made for posing"). The game's skeleton serves its code:
 * parts without boxes that turn everything about a point on the ground, bodies that turn about the neck, heads and legs
 * beside the body instead of hanging from it, a beak with a handle of its own. Here:
 *
 *   - the origin is the centre of weight: the hips of an upright figure, the middle of the body of a long animal;
 *   - one trunk hangs from the root with its pivot at the origin, and carries what is attached to it;
 *   - a part without boxes that is not a node does not exist;
 *   - a part hangs from what it is attached to, and turns where it meets it;
 *   - decoration that never moves by itself is boxes of the part it sits on.
 *
 * Nothing moves in the rest pose: every box keeps the place and orientation it had, only the tree, the pivots, the ends and
 * the frames they are stored in change. A part's place at rest is affine: a rotation `A` (its rest about its pivot after each
 * ancestor's about theirs) and a translation `b`. Chosen a new parent with `(A_p, b_p)` and a new pivot `Q` (a point of the
 * rest pose), the part keeps its rotation, so its rest is `A_p⁻¹ · A`, its stored pivot `A_p⁻¹ · (Q − b_p)`, and its boxes
 * move by the one translation that keeps each point where it was. A box moved into another frame (a decoration into the part
 * it sits on, the trunk into the figure's frame) is turned about its own pivot and that pivot moved: a cube's `rotation` and
 * `pivot` hold exactly that. Pure functions on the reader's parts (shapes.mjs). */

import {composeRotation, decomposeRotation, applyRotation, multiplyRotation, invertRotation, IDENTITY_ROTATION, centreOf, cornersOf, mainCube} from './shapes-space.mjs';

const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
const sameRotation = (a, b) => a.every((n, i) => Math.abs(n - b[i]) < 1e-12);

/** Words of a part's name, lower case, a trailing "part" taken off ("spikePart3" is spike, 3). */
const wordsOf = name => String(name).replace(/([a-z])([A-Z])/g, '$1 $2').replace(/([A-Za-z])(\d)/g, '$1 $2').split(/[^A-Za-z]+/)
  .filter(Boolean).map(word => word.toLowerCase().replace(/(?<=^[a-z]{3,})part$/, ''));
const named = (part, pattern) => wordsOf(part.name).some(word => pattern.test(word));
/** Decoration: what sits on a part and never moves by itself. */
const DECORATION = /^(?:nose|snout|muzzle|beak|comb|wattle|crest|horns?|eyes?|brim|hats?|mane|hump|bristles?|feathers?|whiskers?|spikes?|mushrooms?|ribcage|layers?|jacket|pants|sleeves?)$/;
/** What a figure stands on. */
const LEG = /(?:legs?|foot|feet|thigh|shin|paws?)$/;
/** A part named so moves by itself whatever else its name says (a lower beak opens). */
const JAW = /^(?:jaw|lower)$/;
const BODY = /^(?:body|torso|trunk|belly)$/;
const HEAD = /^head$/;
/** Tolerances, in texels: a point on a box, a leg's top below the trunk's lower end, two ends that are one handle. */
const ON = 1e-3, BELOW = 1, SAME_END = 0.5;
/** A long animal's trunk is at least this much longer front to back than it is tall (a chicken's is 4 : 3; a strider's 8 : 7 is not). */
const LONG = 1.25;
/** A figure without a head whose boxes together are this much longer front to back than tall is a long animal (a silverfish's
 * are 2 : 1; an allay's wings make it 4 : 3). */
const LONG_FIGURE = 1.5;
/** Two boxes this close touch (the game leaves a quarter texel between some it means to meet). */
const TOUCH = 0.5;

// ---- boxes at rest

/** A part's place at rest: `{A, b}`, a point `x` of it at `A·x + b`. */
function placements(parts) {
  const byName = new Map(parts.map(part => [part.name, part])), out = new Map();
  const place = part => {
    if (out.has(part)) return out.get(part);
    out.set(part, null); // a loop (none reaches here: the reader cuts them) stands at the root
    const parent = part.parent ? byName.get(part.parent) : null, up = (parent && place(parent)) ?? {A: IDENTITY_ROTATION, b: [0, 0, 0]};
    const own = composeRotation(part.rest ?? [0, 0, 0]);
    const placed = {A: multiplyRotation(up.A, own), b: add(applyRotation(up.A, sub(part.pivot, applyRotation(own, part.pivot))), up.b)};
    out.set(part, placed);
    return placed;
  };
  for (const part of parts) place(part);
  return out;
}
const at = ({A, b}, point) => add(applyRotation(A, point), b);

/** A cube at rest as an oriented box: its axes `F` (columns), centre and half sizes. */
function boxOf(cube, placed) {
  const own = cube.rotation ? composeRotation(cube.rotation) : IDENTITY_ROTATION, about = cube.pivot ?? centreOf(cube);
  const centre = at(placed, add(applyRotation(own, sub(centreOf(cube), about)), about));
  return {F: multiplyRotation(placed.A, own), centre, half: cube.size.map(n => n / 2)};
}
const local = (box, point) => applyRotation(invertRotation(box.F), sub(point, box.centre));
const world = (box, offset) => add(box.centre, applyRotation(box.F, offset));
/** The point of a box nearest `point` (the point itself inside it). */
const clampTo = (box, point) => world(box, local(box, point).map((n, i) => Math.max(-box.half[i], Math.min(box.half[i], n))));
const distanceTo = (box, point) => distance(point, clampTo(box, point));
/** The middles of a box's six faces: `{axis, side, at, normal}`. */
const facesOf = box => [0, 1, 2].flatMap(axis => [-1, 1].map(side => {
  const offset = [0, 0, 0], normal = [0, 0, 0];
  offset[axis] = side * box.half[axis]; normal[axis] = side;
  return {axis, side, at: world(box, offset), normal: applyRotation(box.F, normal)};
}));
const longest = box => 2 * Math.max(...box.half);

/** Every corner of a part's boxes at rest (second layers lie on their boxes and add nothing). */
const cornersAtRest = (part, placed) => part.cubes.filter(cube => !cube.layer).flatMap(cube => cornersOf(cube).map(corner => at(placed, corner)));
function boundsOf(points) {
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (const point of points) for (let i = 0; i < 3; i++) { lo[i] = Math.min(lo[i], point[i]); hi[i] = Math.max(hi[i], point[i]); }
  return {lo, hi};
}
/** Clearly longer front to back than tall (by `ratio`) and than wide. */
const long = ({lo, hi}, ratio = LONG) => hi[2] - lo[2] >= ratio * (hi[1] - lo[1]) && hi[2] - lo[2] > hi[0] - lo[0] + 1e-6;
/** All of a part's boxes in one box along its main box's axes. */
function wholeBox(main, points) {
  const back = invertRotation(main.F), {lo, hi} = boundsOf(points.map(point => applyRotation(back, point)));
  return {F: main.F, centre: applyRotation(main.F, lo.map((n, i) => (n + hi[i]) / 2)), half: hi.map((n, i) => (n - lo[i]) / 2)};
}
const weightOf = part => part.cubes.filter(cube => !cube.layer).reduce((n, cube) => n + cube.size[0] * cube.size[1] * cube.size[2], 0);

/** Where a part is grabbed: the middle of its main box's far face along the box's long direction from its pivot (all six
 * faces when its sides tie, as a head's do, or when the pivot is half way along it, as a wing's that hangs from the middle of
 * its upper edge), at least a texel from the pivot and not where another part's end already is. Higher, then nearer the
 * front, then the character's right wins a tie. */
function endOf(box, pivot, taken) {
  const length = longest(box), faces = facesOf(box);
  const better = (a, b) => {
    const d = distance(a.at, pivot) - distance(b.at, pivot);
    if (Math.abs(d) > 1e-6) return d > 0;
    for (const [axis, sign] of [[1, 1], [2, 1], [0, -1]]) if (Math.abs(a.at[axis] - b.at[axis]) > 1e-6) return (a.at[axis] - b.at[axis]) * sign > 0;
    return false;
  };
  const ranked = list => [...list].sort((a, b) => better(a, b) ? -1 : better(b, a) ? 1 : 0);
  let across = ranked(faces.filter(face => 2 * box.half[face.axis] >= length - 1e-6));
  if (new Set(across.map(face => face.axis)).size === 1 && Math.abs(distance(across[0].at, pivot) - distance(across[1].at, pivot)) <= 1e-6) across = ranked(faces);
  const order = [...across, ...ranked(faces.filter(face => !across.includes(face)))].filter(face => distance(face.at, pivot) >= 1 - 1e-9);
  const free = order.find(face => !taken.some(end => distance(end, face.at) < SAME_END)) ?? order[0];
  if (free) return free.at;
  // A box under two texels across whose pivot sits at its middle: a texel out along its long direction.
  const far = across[0], direction = sub(far.at, pivot), reach = Math.hypot(...direction);
  return reach > 1e-9 ? add(pivot, direction.map(n => n / reach)) : add(pivot, far.normal);
}

// ---- the rig

/**
 * The rig of `parts` (the reader's: `{name, parent, pivot, rest, cubes, node, …}`, parents named, every inflation applied
 * and second layers marked `layer`), as `{parts, facing, trunk, stance}`: the parts that stay, the trunk first, each with
 * its new `parent`, `pivot`, `end`, `rest` and `cubes` in the model's space with the trunk's pivot at the origin; `facing`
 * 90 for a long animal, else 0. `warn` hears `merged` for each decoration that became boxes of another part.
 */
export function rigParts(parts, {warn = () => {}} = {}) {
  const byName = new Map(parts.map(part => [part.name, part]));
  const placed = placements(parts);
  const solid = part => part.cubes.some(cube => !cube.layer);
  const box = new Map(parts.filter(solid).map(part => [part, boxOf(mainCube(part.cubes), placed.get(part))]));
  const pivotAtRest = part => at(placed.get(part), part.pivot);
  const corners = new Map(parts.filter(solid).map(part => [part, cornersAtRest(part, placed.get(part))]));
  // How far a point is from a part: from the nearest of its boxes (a goat's back legs meet its back, not its chest).
  const boxes = new Map(parts.filter(solid).map(part => [part, part.cubes.filter(cube => !cube.layer).map(cube => boxOf(cube, placed.get(part)))]));
  const reach = (part, point) => Math.min(...boxes.get(part).map(each => distanceTo(each, point)));
  // Below 0, how deep inside the nearest of a part's boxes a point lies.
  const depthIn = (part, point) => Math.min(...boxes.get(part).map(each => {
    const outside = distanceTo(each, point);
    return outside > 0 ? outside : -Math.min(...local(each, point).map((n, i) => each.half[i] - Math.abs(n)));
  }));

  // No invisible parts: what hangs from a part without boxes hangs from the closest part above it that has boxes.
  const above = part => {
    let up = part.parent ? byName.get(part.parent) : null;
    while (up && !solid(up)) up = up.parent ? byName.get(up.parent) : null;
    return up ?? null;
  };
  const solids = parts.filter(solid), nodes = parts.filter(part => part.node && !solid(part));
  const up = new Map(parts.map(part => [part, above(part)]));
  const kids = part => solids.filter(other => up.get(other) === part);

  // One trunk: of the parts that hang from nothing, a body (unless it is a sliver beside something much larger, a blaze's
  // rods beside its head; one called just that before an "upper body"), else the heaviest that is not a head (a baby's head
  // outweighs its body), else the heaviest.
  const roots = solids.filter(part => !up.get(part));
  const pool = roots.filter(part => !named(part, DECORATION)).length ? roots.filter(part => !named(part, DECORATION)) : roots.length ? roots : solids;
  const heaviest = Math.max(...pool.map(weightOf));
  const bodyLike = pool.filter(part => named(part, BODY) && weightOf(part) >= heaviest / 4);
  const plain = bodyLike.filter(part => wordsOf(part.name).every(word => BODY.test(word)));
  const bodies = plain.length ? plain : bodyLike;
  const headless = pool.filter(part => !named(part, HEAD) && weightOf(part) >= heaviest / 4);
  const trunk = (bodies.length ? bodies : headless.length ? headless : pool).reduce((best, part) => weightOf(part) > weightOf(best) + 1e-9 ? part : best);

  // Decoration becomes boxes of the part it sits on: named so, or wholly inside the part it hangs from, carrying nothing but
  // decoration and no place to join.
  const inside = (part, host) => corners.get(part).every(corner => reach(host, corner) <= ON);
  const candidate = new Map();
  const isCandidate = part => {
    if (candidate.has(part)) return candidate.get(part);
    const host = up.get(part);
    const own = part !== trunk && !nodes.some(node => up.get(node) === part) && kids(part).every(isCandidate)
      && ((named(part, DECORATION) && !named(part, JAW)) || inside(part, host ?? trunk));
    candidate.set(part, own);
    return own;
  };
  const hostOf = new Map();
  for (const part of solids) {
    if (!isCandidate(part)) continue;
    let host = up.get(part);
    while (host && isCandidate(host)) host = up.get(host);
    // A loose decoration sits on the nearest part that stays.
    if (!host) host = solids.filter(other => other !== part && !isCandidate(other)).reduce((best, other) => {
      const gap = Math.min(...corners.get(part).map(corner => reach(other, corner)));
      return !best || gap < best.gap - 1e-9 ? {part: other, gap} : best;
    }, null)?.part ?? null;
    if (host) hostOf.set(part, host);
  }
  const cubesOf = new Map(solids.map(part => [part, part.cubes.length]));
  for (const [part, host] of hostOf) { // a part may hold 64 boxes (SHAPE_LIMITS): beyond that a decoration stays a part
    if (cubesOf.get(host) + part.cubes.length > 64) { hostOf.delete(part); continue; }
    cubesOf.set(host, cubesOf.get(host) + part.cubes.length);
  }
  const stays = part => !hostOf.has(part);
  const hostFor = part => { let host = part; while (host && hostOf.has(host)) host = hostOf.get(host); return host; };

  // Upright or long: a trunk at least as tall as it is long front to back, with legs standing below its lower end, is upright,
  // and bends at the lower face of the lowest of its boxes the legs stand below (a villager's body under its robe, an iron
  // golem's waist under its chest). The trunk's boxes together are its box.
  const trunkBox = wholeBox(box.get(trunk), corners.get(trunk)), trunkBounds = boundsOf(corners.get(trunk));
  const legLike = solids.filter(part => part !== trunk && stays(part) && (!up.get(part) || up.get(part) === trunk) && named(part, LEG));
  let hips = null, legs = [];
  if (trunkBounds.hi[1] - trunkBounds.lo[1] >= trunkBounds.hi[2] - trunkBounds.lo[2] - 1e-6) for (const cube of trunk.cubes.filter(cube => !cube.layer)) {
    const own = boxOf(cube, placed.get(trunk)), bottom = boundsOf(facesOf(own).map(face => face.at)).lo[1];
    const standing = legLike.filter(part => boundsOf(corners.get(part)).hi[1] <= bottom + BELOW);
    if (standing.length && (!hips || bottom < hips.bottom - 1e-9)) { hips = {box: own, bottom}; legs = standing; }
  }
  let stance = legs.length ? 'upright' : 'long';

  // A part hangs from what it is attached to: its own parent when that stays; legs of an upright figure from the root, so it
  // bends at the waist; a loose part (one the game hangs from nothing) from a part already in the figure, nearest the trunk
  // first: the one its pivot lies in (a horn on a head), else one it touches (a worm's segment on the next one in), else the
  // trunk.
  const parentOf = new Map([[trunk, null]]);
  const kept = solids.filter(stays);
  const loose = [];
  for (const part of kept) {
    if (part === trunk) continue;
    if (legs.includes(part)) parentOf.set(part, null);
    else if (up.get(part)) parentOf.set(part, hostFor(up.get(part)));
    else loose.push(part);
  }
  const gap = (a, b) => Math.min(...corners.get(a).map(corner => reach(b, corner)), ...corners.get(b).map(corner => reach(a, corner)));
  const lighter = (a, b) => !a || weightOf(b) < weightOf(a) - 1e-9 ? b : a;
  const inFigure = part => { for (let step = part; step; step = parentOf.get(step)) if (step === trunk || legs.includes(step)) return true; return false; };
  const depthOf = part => { let n = 0; for (let step = parentOf.get(part); step; step = parentOf.get(step)) n++; return n; };
  const nearer = (a, b) => !a || depthOf(b) < depthOf(a) || (depthOf(b) === depthOf(a) && weightOf(b) > weightOf(a) + 1e-9) ? b : a;
  loose.sort((a, b) => gap(a, trunk) - gap(b, trunk) || distance(box.get(a).centre, trunkBox.centre) - distance(box.get(b).centre, trunkBox.centre));
  while (loose.length) {
    const placedNow = kept.filter(part => parentOf.has(part) && inFigure(part));
    const next = loose.findIndex(part => placedNow.some(other => gap(part, other) <= TOUCH));
    const part = loose.splice(Math.max(next, 0), 1)[0];
    if (next < 0 || (named(part, LEG) && gap(part, trunk) <= TOUCH)) { parentOf.set(part, trunk); continue; }
    // The game's pivot says where it hangs only when it lies near the part itself (not at the middle of the figure).
    const pivot = pivotAtRest(part), own = box.get(part);
    const holder = (distanceTo(own, pivot) <= longest(own) / 4 ? placedNow.filter(other => reach(other, pivot) <= ON).reduce(lighter, null) : null)
      ?? placedNow.filter(other => gap(part, other) <= TOUCH).reduce(nearer, null);
    parentOf.set(part, holder);
  }
  for (const node of nodes) parentOf.set(node, up.get(node) ? hostFor(up.get(node)) : trunk);
  // A trunk that carries nothing does not bend at a waist: its legs hang from it (it is then the one part that carries others).
  if (legs.length && ![...parentOf.values()].includes(trunk)) {
    for (const leg of legs) parentOf.set(leg, trunk);
    legs = []; hips = null; stance = 'long';
  }

  // Parents before children: the trunk and what hangs from it, then the legs, each in the order the shape gives its parts.
  const ordered = () => {
    const out = [], childrenOf = new Map();
    for (const part of [...kept, ...nodes].sort((a, b) => parts.indexOf(a) - parts.indexOf(b))) {
      const parent = parentOf.get(part);
      if (!childrenOf.has(parent)) childrenOf.set(parent, []);
      childrenOf.get(parent).push(part);
    }
    const visit = part => { out.push(part); for (const child of childrenOf.get(part) ?? []) visit(child); };
    visit(trunk);
    for (const root of childrenOf.get(null) ?? []) if (root !== trunk) visit(root);
    return out;
  };
  let order = ordered();

  // Joints. The trunk: the middle of its lower face when upright, of its box when long. Any other part meets its parent at
  // its face nearest the parent's box: it turns about the game's pivot, brought onto its box, when that lies within a quarter
  // of the box's length of that face (a shoulder at the top of an arm, beside the body), else about the face's middle (a
  // spider's abdomen the game turns about its own middle). A node stays where the game put it.
  const pivot = new Map();
  pivot.set(trunk, hips ? facesOf(hips.box).reduce((a, b) => b.normal[1] < a.normal[1] ? b : a).at : trunkBox.centre);
  for (const part of order) {
    if (part === trunk) continue;
    if (!solid(part)) { pivot.set(part, pivotAtRest(part)); continue; }
    // The face nearest the parent's boxes, deepest inside them when several reach in (a leg's top within the body, not its
    // back); of faces equally near, the one facing the parent's middle most.
    const own = box.get(part), parent = parentOf.get(part) ?? trunk;
    const inward = sub(box.get(parent).centre, own.centre), facingParent = face => face.normal[0] * inward[0] + face.normal[1] * inward[1] + face.normal[2] * inward[2];
    const meets = facesOf(own).reduce((best, face) => {
      const gap = depthIn(parent, face.at) - depthIn(parent, best.at);
      return gap < -1e-6 || (Math.abs(gap) <= 1e-6 && facingParent(face) > facingParent(best) + 1e-9) ? face : best;
    });
    const game = pivotAtRest(part), onBox = clampTo(own, game), quarter = longest(own) / 4;
    const fromFace = Math.abs(local(own, onBox)[meets.axis] - meets.side * own.half[meets.axis]);
    pivot.set(part, distance(game, onBox) <= quarter && fromFace <= quarter ? onBox : meets.at);
  }
  // No other part turns at the origin: a leg whose joint falls on the hips (a bat's feet, centred under its body) is no leg to
  // bend over, and the figure is long: its origin the middle of its body, everything hanging from it.
  if (legs.some(leg => distance(pivot.get(leg), pivot.get(trunk)) < 1e-6)) {
    for (const leg of legs) parentOf.set(leg, trunk);
    legs = []; hips = null; stance = 'long'; pivot.set(trunk, trunkBox.centre); order = ordered();
  }
  // Any other part whose joint fell on the origin (a middle slice of a cube the trunk sits in) turns at the nearest middle of its
  // own faces that is not there.
  for (const part of order) {
    if (part === trunk || !solid(part) || distance(pivot.get(part), pivot.get(trunk)) >= 1e-6) continue;
    const faces = facesOf(box.get(part)).filter(face => distance(face.at, pivot.get(trunk)) >= 1e-6);
    if (faces.length) pivot.set(part, faces.reduce((a, b) => distance(b.at, pivot.get(trunk)) < distance(a.at, pivot.get(trunk)) - 1e-9 ? b : a).at);
  }

  // Ends. The trunk: the middle of its upper face when upright. When long, of the face its head is on: its front or back when
  // it is clearly longer front to back than it is tall (the side its head is on, the front without a head), else the face
  // toward its head (the upper face without a head).
  const end = new Map(), taken = [];
  const head = order.find(part => part !== trunk && solid(part) && named(part, HEAD));
  const trunkFaces = facesOf(trunkBox), along = direction => trunkFaces.reduce((a, b) => b.normal[direction[0]] * direction[1] > a.normal[direction[0]] * direction[1] ? b : a);
  let trunkEnd = along([1, 1]);
  if (stance === 'long') {
    const toward = head && sub(box.get(head).centre, trunkBox.centre);
    if (long(trunkBounds)) trunkEnd = along([2, toward && toward[2] < -1e-6 ? -1 : 1]);
    else if (toward) {
      const offset = local(trunkBox, box.get(head).centre), axis = [0, 1, 2].reduce((a, b) => Math.abs(offset[b]) / trunkBox.half[b] > Math.abs(offset[a]) / trunkBox.half[a] + 1e-9 ? b : a);
      trunkEnd = trunkFaces.find(face => face.axis === axis && face.side === (offset[axis] < 0 ? -1 : 1));
    }
  }
  // On a box of the trunk (the middle of its boxes' face may fall between them), at least a texel from its pivot (else at its
  // farthest face, as a flat base's).
  const onTrunk = point => boxes.get(trunk).map(each => clampTo(each, point)).reduce((a, b) => distance(b, point) < distance(a, point) - 1e-9 ? b : a);
  let trunkGrab = onTrunk(trunkEnd.at);
  if (distance(trunkGrab, pivot.get(trunk)) < 1 - 1e-9) trunkGrab = onTrunk(trunkFaces.reduce((a, b) => distance(b.at, pivot.get(trunk)) > distance(a.at, pivot.get(trunk)) + 1e-9 ? b : a).at);
  end.set(trunk, trunkGrab); taken.push(trunkGrab);
  for (const part of order) {
    if (part === trunk) continue;
    const grab = solid(part) ? endOf(box.get(part), pivot.get(part), taken) : pivot.get(part);
    end.set(part, grab);
    if (solid(part)) taken.push(grab);
  }
  // A long animal is seen first from its side, where its bones lie in the picture: its trunk's bone runs to its front or back,
  // or, without a head, the whole figure is clearly long (a worm of segments).
  const facing = stance === 'long' && (Math.abs(trunkEnd.normal[2]) > Math.SQRT1_2 || (!head && long(boundsOf(kept.flatMap(part => corners.get(part))), LONG_FIGURE))) ? 90 : 0;

  // The stored form, the trunk's pivot at the origin. A part that carries other parts is stored in the figure's frame, its own
  // rest folded into its boxes, so what hangs from it turns and tilts about the figure's axes (a laid-down body's head turns
  // about the upright, not about the body's length); any other part keeps its rest (a raised arm still holds its item along it).
  const origin = pivot.get(trunk);
  const carries = new Set([...parentOf].filter(([part, parent]) => parent && solid(part)).map(([, parent]) => parent));
  const frame = part => part === trunk || carries.has(part) ? IDENTITY_ROTATION : placed.get(part).A;
  const stored = new Map();
  const out = order.map(part => {
    const parent = parentOf.get(part), G = frame(part), Q = sub(pivot.get(part), origin);
    const Gp = parent ? frame(parent) : IDENTITY_ROTATION, bp = parent ? stored.get(parent).b : [0, 0, 0];
    const P = applyRotation(invertRotation(Gp), sub(Q, bp)), b = sub(Q, applyRotation(G, P));
    stored.set(part, {G, b});
    const into = {G, b};
    const from = owner => ({A: placed.get(owner).A, b: sub(placed.get(owner).b, origin)});
    const merged = solids.filter(other => hostOf.has(other) && hostFor(other) === part);
    for (const other of merged) warn('merged', {bone: other.name, into: part.name});
    return {...part, parent: parent?.name ?? null, pivot: P, end: add(P, applyRotation(invertRotation(G), sub(sub(end.get(part), origin), Q))),
      rest: restOf(part.rest, multiplyRotation(invertRotation(Gp), G)),
      cubes: [part, ...merged].flatMap(owner => owner.cubes.map(cube => moved(cube, from(owner), into)))};
  });
  return {parts: out, facing, trunk: trunk.name, stance};
}

/** A rest of `matrix`: the part's own angles when that is still its rest (one turn has more than one way to write it). */
const restOf = (own = [0, 0, 0], matrix) => sameRotation(composeRotation(own), matrix) ? own.slice() : decomposeRotation(matrix);

/** A cube of a part placed at `from` (`{A, b}`) moved into the frame `into` (`{G, b}`), the same at rest: a translation when the
 * frames turn alike, else a turn about its pivot and the pivot moved. */
function moved(cube, from, into) {
  const back = invertRotation(into.G);
  if (sameRotation(from.A, into.G)) {
    const shift = applyRotation(back, sub(from.b, into.b));
    return {...cube, origin: add(cube.origin, shift), ...(cube.pivot ? {pivot: add(cube.pivot, shift)} : {})};
  }
  const own = cube.rotation ? composeRotation(cube.rotation) : IDENTITY_ROTATION, about = cube.pivot ?? centreOf(cube);
  const turn = multiplyRotation(back, multiplyRotation(from.A, own)), pivot = applyRotation(back, sub(at(from, about), into.b));
  const out = {...cube, origin: add(cube.origin, sub(pivot, about))};
  delete out.rotation; delete out.pivot;
  if (!sameRotation(turn, IDENTITY_ROTATION)) { out.rotation = decomposeRotation(turn); out.pivot = pivot; }
  return out;
}

/** Each part of a box model (the stored form) at rest: a Map from id to `{A, b}`, a point `x` of the part at `A·x + b`. For
 * pictures, tests and placing what the game draws in code (mob-blocks.mjs). */
export function restPlacement(model) {
  const parts = model.parts.map(part => ({name: part.id, parent: part.parent, pivot: part.pivot, rest: part.rest}));
  const placed = placements(parts);
  return new Map(parts.map(part => [part.name, placed.get(part)]));
}
/** Every corner of every box of a box model at rest, in the model's space, by part id (second layers left out). */
export function restCorners(model) {
  const placed = restPlacement(model);
  return new Map(model.parts.map(part => [part.id, cornersAtRest(part, placed.get(part.id))]));
}
