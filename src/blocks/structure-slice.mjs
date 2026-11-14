import {pacer} from './structure-readers.mjs';
import {VIEWS} from './structure-blocks.mjs';

/** A 3D build cut into the flat world a block layer draws (docs/BUILDS.md, "Slicing"). The view says which horizontal
 * axis is depth and which way it is looked along (structure-blocks.mjs); the slice is either one layer of depth
 * (`{mode: 'layer', depth}`, 0 the layer nearest the viewer) or the nearest block along the depth (`{mode:
 * 'nearest'}`, what a person sees from that side). Up stays up.
 *
 * The wall, when asked for, is a second world for a layer behind: where the main cell is empty or see-through, the
 * first solid block behind it along the depth (behind the layer cut, or behind the see-through block seen). Solid
 * is what `mapStates` says: a full block the catalogue calls opaque. So a cut through a cave shows the rock it cuts
 * on the main layer and the cave's back wall behind the air, and a house seen from the front shows its front wall and,
 * through its windows, the room's back wall. */

/** The index steps of a view over cells `(y · size.z + z) · size.x + x`: a column `c` of the picture, a depth `d`
 * from the viewer, a row `y` from the ground: `base + c · col + d · depth + y · up`. */
export function viewSteps(view, {x: X, z: Z}) {
  switch (view) {
    case 'back': return {columns: X, depths: Z, base: X - 1, col: -1, depth: X};
    case 'left': return {columns: Z, depths: X, base: 0, col: X, depth: 1};
    case 'right': return {columns: Z, depths: X, base: (Z - 1) * X + X - 1, col: -X, depth: -1};
    default: return {columns: X, depths: Z, base: (Z - 1) * X, col: 1, depth: -X};
  }
}

/** The slice of `build` (the neutral form) through `mapping` (`mapStates`): `{view, slice, depths, columns, width,
 * height, left, bottom, main, wall}`, `main` and `wall` the blocks (`mapping.blocks` index plus one) of the cells
 * that hold any, trimmed to them, row-major from the top row down; `left` and `bottom` where the trimmed box starts in
 * the view's columns and the build's rows. An empty slice has width and height 0. */
export async function sliceBuild(build, mapping, {view = 'front', slice = {mode: 'nearest'}, wall: withWall = false, signal} = {}) {
  view = VIEWS.includes(view) ? view : 'front';
  const {out, solid} = mapping, cells = build.cells, pause = pacer(signal);
  const {columns, depths, base, col, depth: step} = viewSteps(view, build.size);
  const up = build.size.x * build.size.z, rows = build.size.y;
  const layer = slice?.mode === 'layer';
  const at = layer ? Math.max(0, Math.min(depths - 1, Math.floor(Number(slice.depth) || 0))) : 0;
  const main = new Uint16Array(columns * rows), wall = withWall ? new Uint16Array(columns * rows) : null;
  for (let y = 0; y < rows; y++) {
    const row = (rows - 1 - y) * columns;
    for (let c = 0; c < columns; c++) {
      const start = base + c * col + y * up;
      let shown = 0, from = 0;
      if (layer) { shown = depths ? out[cells[start + at * step]] : 0; from = at; }
      else {
        for (let d = 0; d < depths; d++) {
          const s = cells[start + d * step];
          if (out[s]) { shown = out[s]; from = d; break; }
        }
      }
      main[row + c] = shown;
      if (wall && depths) {
        const state = cells[start + from * step];
        if (layer ? !(shown && solid[state]) : shown && !solid[state]) {
          for (let d = from + 1; d < depths; d++) {
            const s = cells[start + d * step];
            if (solid[s]) { wall[row + c] = out[s]; break; }
          }
        }
      }
    }
    if ((y & 7) === 7) await pause();
  }
  return trim({view, slice: layer ? {mode: 'layer', depth: at} : {mode: 'nearest'}, depths, columns, rows, main, wall});
}

/** The slice trimmed to the cells that hold a block, on either grid. */
function trim({view, slice, depths, columns, rows, main, wall}) {
  let x0 = columns, x1 = -1, y0 = rows, y1 = -1;
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < columns; c++) {
      const i = r * columns + c;
      if (!main[i] && !(wall && wall[i])) continue;
      if (c < x0) x0 = c; if (c > x1) x1 = c; if (r < y0) y0 = r; if (r > y1) y1 = r;
    }
  }
  const width = x1 < 0 ? 0 : x1 - x0 + 1, height = x1 < 0 ? 0 : y1 - y0 + 1;
  const cut = grid => {
    if (!grid) return null;
    if (width === columns && height === rows) return grid;
    const outGrid = new Uint16Array(width * height);
    for (let r = 0; r < height; r++) outGrid.set(grid.subarray((y0 + r) * columns + x0, (y0 + r) * columns + x0 + width), r * width);
    return outGrid;
  };
  return {view, slice, depths, columns, width, height, left: width ? x0 : 0, bottom: height ? rows - 1 - y1 : 0, main: cut(main), wall: cut(wall)};
}

/** How many cells of each block a slice holds (index the block's value), main and wall together. */
export function blockCounts(sliced, blockCount) {
  const counts = new Uint32Array(blockCount + 1);
  for (const grid of [sliced.main, sliced.wall]) if (grid) for (let i = 0; i < grid.length; i++) counts[grid[i]]++;
  counts[0] = 0;
  return counts;
}

/** A small picture of the slice in its blocks' mean colours, the wall behind the main layer at a little over half
 * the brightness: `{width, height, scale, data}` (straight RGBA), one pixel for `scale` by `scale` cells, the larger
 * side at most `maxSide`. */
export function previewRaster(sliced, blocks, {maxSide = 256, wallShade = 0.55} = {}) {
  const {width: w, height: h, main, wall} = sliced;
  const scale = Math.max(1, Math.ceil(Math.max(w, h) / maxSide));
  const width = Math.ceil(w / scale), height = Math.ceil(h / scale), data = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * scale * w + x * scale, o = (y * width + x) * 4;
      let value = main?.[i] ?? 0, shade = 1;
      if (!value && wall?.[i]) { value = wall[i]; shade = wallShade; }
      if (!value) continue;
      const [r, g, b] = blocks[value - 1].color;
      data[o] = r * shade; data[o + 1] = g * shade; data[o + 2] = b * shade; data[o + 3] = 255;
    }
  }
  return {width, height, scale, data};
}
