/** Blocks the game draws on a mob in its own code, which no file of the mob describes (docs/GAME-ART.md, "Blocks on a
 * mob"): the snow golem's carved pumpkin and the mooshroom's mushrooms. Their pictures are the blocks' own, so they are
 * added only where a connected game pack has them; without one the mob is drawn as its files have it.
 *
 * The places are the app's own numbers, measured in the model's space (texels, +Y up, +Z the front) from the boxes of the
 * part a block sits on, so they hold wherever the rig puts the part's joint: where the game puts each block relative to
 * the body or head, at the size it draws it. The pumpkin is a box five eighths of a block a side on the head, its carved
 * face in front: a cube of the head part itself, so the head inside it never draws over it. A mushroom is what the game draws, two flat pictures crossed at right angles, as two boxes without depth in a part
 * of its own that hangs from the body or the head. Pure functions on decoded pictures ({width, height, data}, RGBA). */

import {crop, scaleNearest} from './pictures.mjs';
import {cornersOf} from './shapes-space.mjs';

/** A block picture's side in texels of the character's texture. */
const CELL = 16;
/** A crossed plant's planes span the block's diagonal, as the game stretches them. */
const CROSS_WIDTH = Math.round(CELL * Math.SQRT2 * 0.9 * 1000) / 1000;

const MUSHROOMS = Object.freeze([
  // On the back: right of the spine toward the tail, and in the middle; then on the head. [parent, centre from the middle of
  // the top of the parent's boxes, turn]
  ['body', [3.2, 7.6, -7], 48], ['body', [-2, 7.6, 1.2], 6], ['head', [0, 6.2, -0.3], 78],
]);
/** The bounds of a part's boxes in its own space (second layers left out). */
function boundsOf(part) {
  const points = part.cubes.filter(cube => !cube.layer).flatMap(cornersOf);
  return {lo: [0, 1, 2].map(i => Math.min(...points.map(point => point[i]))), hi: [0, 1, 2].map(i => Math.max(...points.map(point => point[i])))};
}

/** What a mob in a look wears that the game draws in code: `{pieces, blocks}`, `blocks` the pictures it needs, in
 * order: `{key, top?}`, a catalogue key and whether its top picture is meant. Empty for every other mob and look. */
export function mobBlocks(mobId, selection = {}) {
  if (mobId === 'snow_golem') return {pieces: [{kind: 'pumpkin'}], blocks: [{key: 'block/carved_pumpkin'}, {key: 'block/pumpkin'}, {key: 'block/carved_pumpkin', top: true}]};
  if (mobId === 'mooshroom' && !Number(selection['query.is_baby'])) {
    const key = Number(selection['query.variant']) === 1 ? 'block/brown_mushroom' : 'block/red_mushroom';
    return {pieces: MUSHROOMS.map(([parent, centre, turn], i) => ({kind: 'mushroom', parent, centre, turn, index: i + 1})), blocks: [{key}]};
  }
  return {pieces: [], blocks: []};
}

/** `made` ({model, picture}: a character's box model and its decoded texture) with `pieces` added, their pictures
 * (`pictures`, decoded, in the order `mobBlocks` named the blocks; a missing one is null) laid in a row below the
 * texture, one block a cell, at the texture's own density. The pumpkin needs its carved face; its sides fall back to
 * its top, and its top to its face, where a pack lacks them. Answers `made` unchanged when nothing can be added (a picture or a part
 * missing, a texture too narrow for the row). */
export function addMobBlocks(made, {pieces, pictures}) {
  const {model, picture} = made, texture = model.texture;
  const density = picture.width / texture.w;
  if (!pieces.length || !pictures[0] || !Number.isInteger(density) || density < 1 || picture.height !== texture.h * density) return made;
  const cells = pieces[0].kind === 'pumpkin' ? [pictures[0], pictures[1] ?? pictures[2] ?? pictures[0], pictures[2] ?? pictures[0]] : [pictures[0]];
  if (cells.length * CELL > texture.w || texture.h + CELL > 1024) return made;
  const parts = model.parts.map(part => ({...part, cubes: [...part.cubes]})), byId = new Map(parts.map(part => [part.id, part]));
  const row = texture.h, cell = i => ({uv: [i * CELL, row], size: [CELL, CELL]}), mirrored = i => ({uv: [(i + 1) * CELL, row], size: [-CELL, CELL]});
  const added = [];
  for (const piece of pieces) {
    if (piece.kind === 'pumpkin') {
      const head = byId.get('head');
      if (!head) return made;
      // Five eighths of a block, its centre five texels above the bottom of the head, as the game draws it.
      const {lo, hi} = boundsOf(head), size = CELL * 0.625, centre = [(lo[0] + hi[0]) / 2, lo[1] + 5, (lo[2] + hi[2]) / 2];
      head.cubes.push({origin: centre.map(n => n - size / 2), size: [size, size, size],
        uv: {front: cell(0), back: cell(1), right: cell(1), left: cell(1), top: cell(2), bottom: cell(2)}});
    } else {
      const parent = byId.get(piece.parent);
      if (!parent?.cubes.length) continue;
      const {lo, hi} = boundsOf(parent), top = [(lo[0] + hi[0]) / 2, hi[1], (lo[2] + hi[2]) / 2];
      const [x, y, z] = piece.centre.map((n, i) => n + top[i]), bottom = [x, y - CELL / 2, z], centre = [x, y, z];
      const plane = turn => ({origin: [x - CROSS_WIDTH / 2, y - CELL / 2, z], size: [CROSS_WIDTH, CELL, 0], rotation: [0, turn, 0], pivot: centre, uv: {front: cell(0), back: mirrored(0)}});
      let id = `mushroom${piece.index}`;
      for (let n = 2; byId.has(id); n++) id = `mushroom${piece.index}_${n}`;
      const part = {id, name: `Mushroom ${piece.index}`, parent: parent.id, pivot: bottom, end: [x, y + CELL / 2, z],
        cubes: [plane(piece.turn + 45), plane(piece.turn - 45)]};
      byId.set(id, part); added.push(part);
    }
  }
  if (!added.length && pieces[0].kind !== 'pumpkin') return made;
  // The texture grows by one row of cells, each block's picture brought to the texture's density.
  const height = (texture.h + CELL) * density, data = new Uint8ClampedArray(picture.width * height * 4);
  data.set(picture.data);
  cells.forEach((source, i) => {
    if (!source) return;
    const square = Math.min(source.width, source.height), scaled = scaleNearest(crop(source, 0, 0, square, square), CELL * density, CELL * density);
    for (let y = 0; y < scaled.height; y++) data.set(scaled.data.subarray(y * scaled.width * 4, (y + 1) * scaled.width * 4), ((row * density + y) * picture.width + i * CELL * density) * 4);
  });
  return {model: {...model, texture: {w: texture.w, h: texture.h + CELL}, parts: [...parts, ...added]}, picture: {width: picture.width, height, data}};
}
