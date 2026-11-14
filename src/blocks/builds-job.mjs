import {buildError, buildLimits, readStructure} from './structure-readers.mjs';
import {VIEWS, mapStates} from './structure-blocks.mjs';
import {blockCounts, previewRaster, sliceBuild} from './structure-slice.mjs';
import {paletteBlock} from './structure-pictures.mjs';
import {packWorld} from './structure-world.mjs';

/** One job of bringing in a build (docs/BUILDS.md), as the build worker runs it: the file read into the neutral form,
 * its block states mapped to blocks, the slice taken, and, unless only a preview is asked for, the pictures made and
 * the worlds packed. Pure but for `decode` (bytes → a picture) and `pictures` (asks the page for the catalogue
 * pictures a slice uses), so the tests run it in Node.
 *
 * A job: `{source: ArrayBuffer | Uint8Array | Blob, view, slice, wall, left, ground, preview, catalogue, limits}`,
 * `catalogue` the block entries of the merged catalogue (or none, without game art). */

const MAX_MISSING = 256;

async function sourceBytes(source, limits, signal) {
  if (typeof Blob !== 'undefined' && source instanceof Blob) {
    if (source.size > limits.maxFileBytes) throw buildError('file-too-large', {value: limits.maxFileBytes});
    const bytes = new Uint8Array(await source.arrayBuffer());
    if (signal?.aborted) throw buildError('cancelled');
    return bytes;
  }
  if (source instanceof ArrayBuffer) return new Uint8Array(source);
  if (ArrayBuffer.isView(source)) return new Uint8Array(source.buffer, source.byteOffset, source.byteLength);
  throw buildError('not-a-build');
}

/** Runs `job`. Answers `{format, version, dataVersion, size, view, slice, depths, width, height, left, ground, world,
 * wall, blocks, counts, missing, preview, timings}` (docs/BUILDS.md, "What comes out"). */
export async function readBuildJob(job, {decode, signal, onProgress = () => {}, pictures: askPictures = null} = {}) {
  const limits = buildLimits(job?.limits);
  const timings = {};
  let last = performance.now();
  const lap = name => { const now = performance.now(); timings[name] = Math.round((now - last) * 10) / 10; last = now; };
  onProgress({phase: 'reading', done: 0, total: 1});
  const bytes = await sourceBytes(job?.source, limits, signal);
  const build = await readStructure(bytes, {limits, signal, onProgress});
  lap('read_ms');
  const view = VIEWS.includes(job.view) ? job.view : 'front';
  const catalogue = new Map((Array.isArray(job.catalogue) ? job.catalogue : []).filter(entry => typeof entry?.key === 'string').map(entry => [entry.key, entry]));
  const mapping = mapStates(build.palette, view, catalogue);
  onProgress({phase: 'slicing', done: 0, total: 1});
  const sliced = await sliceBuild(build, mapping, {view, slice: job.slice, wall: Boolean(job.wall), signal});
  const counts = blockCounts(sliced, mapping.blocks.length);
  lap('slice_ms');

  // The blocks the slice uses, in the order of the build's palette, numbered from 1 for the worlds.
  const used = [], table = new Uint16Array(mapping.blocks.length + 1);
  mapping.blocks.forEach((block, i) => { if (counts[i + 1]) { used.push({block, cells: counts[i + 1]}); table[i + 1] = used.length; } });
  const missingByName = new Map();
  for (const {block, cells} of used) if (!block.entry) missingByName.set(block.state, (missingByName.get(block.state) ?? 0) + cells);
  const left = Number.isInteger(job.left) ? job.left : 0;
  const ground = Number.isInteger(job.ground) ? job.ground : Math.max(0, sliced.height - 1);
  const top = ground - (sliced.height - 1);
  const result = {
    format: build.format, version: build.version, dataVersion: build.dataVersion, size: build.size,
    view, slice: sliced.slice, depths: sliced.depths, width: sliced.width, height: sliced.height, left, ground,
    world: null, wall: null, blocks: null,
    counts: {cells: sliced.main ? countFilled(sliced.main) : 0, wallCells: sliced.wall ? countFilled(sliced.wall) : 0, blocks: used.length},
    missing: [],
    preview: previewRaster(sliced, mapping.blocks),
    timings,
  };
  if (job.preview) return withMissing(result, missingByName);

  // Pictures: asked of the page for every block the catalogue has, once each, then made into palette pictures.
  onProgress({phase: 'pictures', done: 0, total: used.length});
  const requests = [], seen = new Set();
  for (const {block} of used) {
    if (!block.entry) continue;
    const top = block.variant === 'end' && Boolean(block.entry.top), id = `${block.entry.key}${top ? '|top' : ''}`;
    if (!seen.has(id)) { seen.add(id); requests.push({key: block.entry.key, top}); }
  }
  const given = requests.length && askPictures ? await askPictures(requests) : new Map();
  if (signal?.aborted) throw buildError('cancelled');
  const decoded = new Map();
  for (const request of requests) {
    const id = `${request.key}${request.top ? '|top' : ''}`, bytes = given.get(id);
    if (!bytes) continue;
    try { decoded.set(id, await decode(bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes), `${request.key}.png`)); } catch { /* shown as a stand-in */ }
  }
  const blocks = [];
  let done = 0;
  for (const {block, cells} of used) {
    const id = block.entry ? `${block.entry.key}${block.variant === 'end' && block.entry.top ? '|top' : ''}` : null;
    const picture = id ? decoded.get(id) ?? null : null;
    const record = paletteBlock(picture ? block : {...block, entry: null}, picture);
    if (!picture && block.entry) missingByName.set(block.state, (missingByName.get(block.state) ?? 0) + cells);
    blocks.push(record);
    onProgress({phase: 'pictures', done: ++done, total: used.length});
    if (signal?.aborted) throw buildError('cancelled');
  }
  result.blocks = blocks;
  lap('pictures_ms');
  onProgress({phase: 'packing', done: 0, total: 1});
  result.world = packWorld(sliced.main, sliced.width, sliced.height, {left, top, table});
  result.wall = sliced.wall ? packWorld(sliced.wall, sliced.width, sliced.height, {left, top, table}) : null;
  lap('pack_ms');
  onProgress({phase: 'done', done: 1, total: 1});
  return withMissing(result, missingByName);
}

/** The blocks shown as stand-ins, by the name of their state: how many names and cells, and the names with their
 * cells, most first (at most 256 of them). */
function withMissing(result, byName) {
  const missing = [...byName].map(([name, cells]) => ({name, cells})).sort((a, b) => b.cells - a.cells || (a.name < b.name ? -1 : 1));
  result.counts.missing = missing.length;
  result.counts.missingCells = missing.reduce((n, m) => n + m.cells, 0);
  result.missing = missing.slice(0, MAX_MISSING);
  return result;
}

function countFilled(grid) {
  let n = 0;
  for (let i = 0; i < grid.length; i++) if (grid[i]) n++;
  return n;
}
