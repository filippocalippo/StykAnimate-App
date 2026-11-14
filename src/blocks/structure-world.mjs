import {buildError} from './structure-readers.mjs';

/** A grid of cells written in the packed form a block world crosses to the engine in (docs/engine/blocks.md, "The
 * packed form"), little-endian: `SBW1`, the count of chunks (u32), each chunk's `cx` and `cy` (i16 each) in the
 * stored order (by row of chunks, then column), then each chunk's 4,096 cells (u16 each), row-major. Chunks with
 * nothing in them are left out. The limits are the grid's: chunk coordinates from −1,024 to 1,023 and at most 1,024
 * chunks in a world. */

export const CHUNK = 64;
export const MAX_CHUNK_COORD = 1024;
export const MAX_WORLD_CHUNKS = 1024;
const MAGIC = [0x53, 0x42, 0x57, 0x31];
const littleEndian = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;

/** Packs `grid` (`width` by `height`, row-major) with its top-left cell at world cell (`left`, `top`); each value goes
 * through `table` (a value's value in the world; 0 stays empty) when one is given. Answers the bytes, or null when
 * nothing is filled. Refuses, before the bytes are allocated, a grid that would reach beyond the world's edge or
 * spread over more chunks than a world may hold. */
export function packWorld(grid, width, height, {left = 0, top = 0, table = null} = {}) {
  if (!width || !height) return null;
  const cx0 = Math.floor(left / CHUNK), cx1 = Math.floor((left + width - 1) / CHUNK);
  const cy0 = Math.floor(top / CHUNK), cy1 = Math.floor((top + height - 1) / CHUNK);
  if (cx0 < -MAX_CHUNK_COORD || cy0 < -MAX_CHUNK_COORD || cx1 >= MAX_CHUNK_COORD || cy1 >= MAX_CHUNK_COORD) throw buildError('outside-the-world');
  // Which chunks hold anything: counted first, so the bytes are allocated once at their size.
  const filled = [];
  for (let cy = cy0; cy <= cy1; cy++) {
    for (let cx = cx0; cx <= cx1; cx++) {
      if (chunkHasCells(grid, width, height, left, top, cx, cy, table)) filled.push([cx, cy]);
    }
  }
  if (!filled.length) return null;
  if (filled.length > MAX_WORLD_CHUNKS) throw buildError('too-many-chunks', {value: MAX_WORLD_CHUNKS});
  const n = filled.length, bytes = new Uint8Array(8 + n * 4 + n * CHUNK * CHUNK * 2), view = new DataView(bytes.buffer);
  bytes.set(MAGIC);
  view.setUint32(4, n, true);
  const cellsAt = 8 + n * 4;
  const cells = littleEndian ? new Uint16Array(bytes.buffer, cellsAt, n * CHUNK * CHUNK) : null;
  filled.forEach(([cx, cy], i) => {
    view.setInt16(8 + i * 4, cx, true);
    view.setInt16(10 + i * 4, cy, true);
    const x0 = Math.max(0, cx * CHUNK - left), x1 = Math.min(width, (cx + 1) * CHUNK - left);
    const y0 = Math.max(0, cy * CHUNK - top), y1 = Math.min(height, (cy + 1) * CHUNK - top);
    for (let y = y0; y < y1; y++) {
      const row = (top + y - cy * CHUNK) * CHUNK - cx * CHUNK + left;
      for (let x = x0; x < x1; x++) {
        const value = table ? table[grid[y * width + x]] : grid[y * width + x];
        if (!value) continue;
        const index = i * CHUNK * CHUNK + row + x;
        if (cells) cells[index] = value; else view.setUint16(cellsAt + index * 2, value, true);
      }
    }
  });
  return bytes;
}

function chunkHasCells(grid, width, height, left, top, cx, cy, table) {
  const x0 = Math.max(0, cx * CHUNK - left), x1 = Math.min(width, (cx + 1) * CHUNK - left);
  const y0 = Math.max(0, cy * CHUNK - top), y1 = Math.min(height, (cy + 1) * CHUNK - top);
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const value = grid[y * width + x];
      if (value && (!table || table[value])) return true;
    }
  }
  return false;
}
