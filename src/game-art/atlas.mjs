import {ATLAS_CELL} from './build.mjs';

export const ATLAS_COLUMNS = 64;

/** One picture holding every block and item at 16 pixels (an animated one its first frame, a tinted one in its
 * default tint), so a palette of thousands of blocks draws from a single image. Each listed entry gets `atlas`, its
 * cell index: column `atlas % columns`, row `floor(atlas / columns)`. Returns the atlas description, or null when no
 * entry has a cell. */
export async function buildAtlas(entries, cells, pictures, {columns = ATLAS_COLUMNS} = {}) {
  const listed = entries.filter(entry => cells.has(entry.key));
  if (!listed.length) return null;
  const rows = Math.ceil(listed.length / columns), width = columns * ATLAS_CELL, height = rows * ATLAS_CELL;
  const data = new Uint8ClampedArray(width * height * 4);
  listed.forEach((entry, index) => {
    const cell = cells.get(entry.key), x = (index % columns) * ATLAS_CELL, y = Math.floor(index / columns) * ATLAS_CELL;
    for (let row = 0; row < ATLAS_CELL; row++)
      data.set(cell.data.subarray(row * ATLAS_CELL * 4, (row + 1) * ATLAS_CELL * 4), ((y + row) * width + x) * 4);
    entry.atlas = index;
  });
  const picture = await pictures.add({width, height, data});
  return {picture, cell: ATLAS_CELL, columns, rows, width, height, count: listed.length};
}
