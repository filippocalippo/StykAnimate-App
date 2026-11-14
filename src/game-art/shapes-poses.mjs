/** Shapes the game assembles in its own code, put together here by hand (docs/GAME-ART.md, "Poses written by hand").
 *
 * The ender dragon's geometry file holds its parts, not the creature: one neck box that the game draws five times
 * for the neck and twelve times for the tail, a head and limbs stored as if each stood at the origin, and one wing
 * that the game mirrors for the other side. Each frame the game places them in code, which no file records. The
 * numbers below are the app's own rest pose for it: wings spread level and swept back a little, the neck rising in a
 * gentle curve to a level head, the tail drooping and lifting at its tip, the legs tucked back as the dragon flies.
 * Every box and texture coordinate is the geometry's own; only where each part sits and how it turns is written
 * here. Pure functions on a resolved geometry (shapes.mjs `resolveGeometry`), in the game's space (front −Z, its
 * rotation convention). */

const add = (a, b) => a.map((n, i) => n + b[i]);
const sub = (a, b) => a.map((n, i) => n - b[i]);
const RADIANS = Math.PI / 180;

/** A bone's copy moved by `delta` (its boxes and places to join with it), with a new name, parent and rotation. */
function placed(bone, {name = bone.name, parent = null, delta = [0, 0, 0], rotation = null}) {
  const cubes = (bone.cubes ?? []).map(cube => ({...cube, origin: add(cube.origin, delta), ...(Array.isArray(cube.pivot) ? {pivot: add(cube.pivot, delta)} : {})}));
  const locators = bone.locators && typeof bone.locators === 'object' ? Object.fromEntries(Object.entries(bone.locators)
    .map(([key, value]) => [key, Array.isArray(value) ? add(value, delta) : Array.isArray(value?.offset) ? {...value, offset: add(value.offset, delta)} : value])) : undefined;
  const out = {...bone, name, parent, pivot: add(bone.pivot ?? [0, 0, 0], delta), cubes, ...(locators ? {locators} : {})};
  delete out.rotation;
  if (rotation) out.rotation = rotation;
  return out;
}
/** A bone mirrored left to right about the plane x = `about`: boxes reflected, their box layouts mirrored. */
function mirrored(bone, about) {
  const flip = x => 2 * about - x;
  return {...bone, pivot: [flip(bone.pivot[0]), bone.pivot[1], bone.pivot[2]],
    ...(bone.rotation ? {rotation: [bone.rotation[0], -bone.rotation[1], -bone.rotation[2]]} : {}),
    cubes: bone.cubes.map(cube => ({...cube, origin: [flip(cube.origin[0] + cube.size[0]), cube.origin[1], cube.origin[2]], mirror: !(cube.mirror ?? bone.mirror ?? false),
      ...(Array.isArray(cube.pivot) ? {pivot: [flip(cube.pivot[0]), cube.pivot[1], cube.pivot[2]]} : {}),
      ...(Array.isArray(cube.rotation) ? {rotation: [cube.rotation[0], -cube.rotation[1], -cube.rotation[2]]} : {})}))};
}

/** The dragon's rest pose, in the game's units: a chain of segments is laid out from where it starts, each segment
 * ten texels on from the last at its own angle (degrees, raising positive). */
const DRAGON = Object.freeze({
  // The neck leaves the body's front a little below its middle and rises to the head.
  neck: {start: [0, 4, -12], step: 10, angles: [26, 20, 12, 4, 0]},
  // The tail leaves the body's back above its middle, droops, and lifts at its tip.
  tail: {start: [0, 14, 60], step: 10, angles: [-8, -8, -6, -5, -3, -1, 0, 2, 3, 5, 6, 8]},
  // Wings: swept back, raised a little; tips drooping a little. Limbs tucked back as in flight.
  wing: [0, 10, -6], wingtip: [0, 0, 14],
  frontleg: [70, 0, 0], frontlegtip: [-30, 0, 0], frontfoot: [40, 0, 0],
  rearleg: [55, 0, 0], rearlegtip: [30, 0, 0], rearfoot: [40, 0, 0],
});
// Where the game's limb parts hang from their parent, as the file writes it (`24 - offset` in Y, from the origin):
// the tip of a leg and its foot are stored at their own small offsets, which the game adds to the parent's place.
const LIMB_ORIGIN = [0, 24, 0];

function assembleDragon(resolved) {
  const bones = new Map(resolved.bones.filter(bone => typeof bone?.name === 'string').map(bone => [bone.name.toLowerCase(), bone]));
  const need = ['head', 'neck', 'body', 'wing', 'wingtip', 'wing1', 'wingtip1', 'rearleg', 'rearlegtip', 'rearfoot', 'frontleg', 'frontlegtip', 'frontfoot',
    'rearleg1', 'rearlegtip1', 'rearfoot1', 'frontleg1', 'frontlegtip1', 'frontfoot1'];
  if (need.some(name => !bones.has(name))) return null;
  const bone = name => bones.get(name), out = [placed(bone('body'), {})];
  // A chain of copies of the neck box, each segment's pivot where it meets the one before.
  const chain = (prefix, parent, {start, step, angles}, direction) => {
    let at = start, last = parent;
    angles.forEach((angle, i) => {
      const name = `${prefix}${i + 1}`, centre = at, toward = [0, Math.sin(angle * RADIANS) * step, direction * Math.cos(angle * RADIANS) * step];
      const segment = placed(bone('neck'), {name, parent: last, delta: sub(centre, bone('neck').pivot)});
      segment.pivot = sub(centre, toward.map(n => n / 2));
      out.push(segment);
      last = name; at = add(at, toward);
    });
    return {end: at, last};
  };
  const neck = chain('neck', 'body', DRAGON.neck, -1);
  // The head's own place is the origin of its boxes: it goes where a sixth segment would be, as the game puts it.
  const head = placed(bone('head'), {name: 'head', parent: neck.last, delta: sub(neck.end, bone('head').pivot)});
  out.push(head);
  if (bones.has('jaw')) out.push(placed(bone('jaw'), {name: 'jaw', parent: 'head', delta: sub(head.pivot, bone('head').pivot)}));
  chain('tail', 'body', DRAGON.tail, 1);
  // Wings: the stored one as it is; its tip hung from its far end. The other side is the stored second wing,
  // mirrored about its own pivot, as the game draws it.
  const wing = bone('wing'), tipAt = [wing.pivot[0] - 56, wing.pivot[1], wing.pivot[2]];
  out.push(placed(wing, {parent: 'body', rotation: DRAGON.wing}));
  out.push(placed(bone('wingtip'), {parent: 'wing', delta: sub(tipAt, bone('wingtip').pivot), rotation: DRAGON.wingtip}));
  const other = bone('wing1');
  out.push(mirrored(placed(other, {parent: 'body', rotation: DRAGON.wing}), other.pivot[0]));
  const otherTipAt = [other.pivot[0] + 56, other.pivot[1], other.pivot[2]];
  const otherTip = placed(bone('wingtip1'), {parent: 'wing1', delta: sub(otherTipAt, bone('wingtip1').pivot), rotation: DRAGON.wingtip});
  out.push(mirrored(otherTip, otherTip.pivot[0]));
  // Legs: each upper leg where the file puts it; its tip and foot hung from it at their stored offsets.
  for (const side of ['', '1']) for (const limb of ['front', 'rear']) {
    const leg = bone(`${limb}leg${side}`), tip = bone(`${limb}legtip${side}`), foot = bone(`${limb}foot${side}`);
    out.push(placed(leg, {parent: 'body', rotation: DRAGON[`${limb}leg`]}));
    const tipPivot = add(leg.pivot, sub(tip.pivot, LIMB_ORIGIN));
    out.push(placed(tip, {parent: leg.name, delta: sub(tipPivot, tip.pivot), rotation: DRAGON[`${limb}legtip`]}));
    const footPivot = add(tipPivot, sub(foot.pivot, LIMB_ORIGIN));
    out.push(placed(foot, {parent: tip.name, delta: sub(footPivot, foot.pivot), rotation: DRAGON[`${limb}foot`]}));
  }
  return {...resolved, bones: out};
}

const ASSEMBLIES = Object.freeze({'geometry.dragon': assembleDragon});

/** Bones the game moves into place in its code each frame, by the app's own numbers: how far each moves, in the
 * game's units and space (front −Z), by geometry and bone name (lower case). The game's animation files write these
 * moves in two conventions that cannot both be read by one rule (a wolf's measured down from the top of its space, a
 * guardian's as the place itself), and the reader leaves animation positions out (docs/GAME-ART.md, "Poses written by
 * hand"), so they are written here. Everything else of the shape, and the rotations its animations give, stay. */
const GUARDIAN = Object.freeze({
  // The eye on the front of the body; each spike at the middle of one of the body's twelve edges (its 16-texel
  // cube centred on y 8), turned outward by the game's own setup.
  eye: [0, 0, -8.25],
  ...Object.fromEntries([[0, 16, 8], [0, 16, -8], [8, 16, 0], [-8, 16, 0], [-8, 8, -8], [8, 8, -8], [8, 8, 8], [-8, 8, 8],
    [0, 0, 8], [0, 0, -8], [8, 0, 0], [-8, 0, 0]].map((at, i) => [`spikepart${i}`, sub(at, [0, 24, 0])])),
});
const MOVES = Object.freeze({
  // The wolf's mane sits five texels ahead of its body's pivot, where the game puts it; the file leaves it level with
  // the body, so the two draw apart from the side.
  'geometry.wolf': {upperbody: [0, 0, -5]},
  'geometry.guardian': GUARDIAN,
  'geometry.guardian.v1.8': GUARDIAN,
});

/** A resolved geometry with the bones the game moves in its code moved as it moves them (`MOVES`), each with what
 * hangs from it: `{resolved, moved}`, `moved` the names of the bones moved (empty, and the same geometry, for every
 * other shape). */
export function movedShape(resolved) {
  const moves = MOVES[resolved?.identifier];
  if (!moves) return {resolved, moved: []};
  const bones = (resolved.bones ?? []).filter(bone => typeof bone?.name === 'string');
  const parentOf = new Map(bones.map(bone => [bone.name.toLowerCase(), typeof bone.parent === 'string' ? bone.parent.toLowerCase() : null]));
  // A bone moves by the sum of its own move and those of the bones above it.
  const deltaOf = name => {
    let delta = [0, 0, 0];
    for (let at = name, depth = 0; at && depth < 256; at = parentOf.get(at), depth++) if (moves[at]) delta = add(delta, moves[at]);
    return delta;
  };
  const moved = [];
  const out = resolved.bones.map(bone => {
    if (typeof bone?.name !== 'string') return bone;
    const delta = deltaOf(bone.name.toLowerCase());
    if (delta.every(n => n === 0)) return bone;
    moved.push(bone.name);
    const rotation = bone.rotation;
    const placedBone = placed(bone, {parent: bone.parent ?? null, delta});
    if (rotation) placedBone.rotation = rotation;
    if (bone.parent === undefined) delete placedBone.parent;
    return placedBone;
  });
  return {resolved: {...resolved, bones: out}, moved};
}

/** The shape the app assembles by hand for a geometry the game puts together in its code, or null for every other
 * geometry. Its rest pose is complete: the game's standing animations do not apply to it. */
export function assembledShape(resolved) {
  const assemble = ASSEMBLIES[resolved?.identifier];
  return assemble ? assemble(resolved) : null;
}
