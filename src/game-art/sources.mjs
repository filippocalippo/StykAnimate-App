import {parseLooseJSON} from './catalog.mjs';
import {ZipError} from '../zip-reader.mjs';

// A damaged file is skipped and counted; running out of a budget ends the job.
const BUDGET_CODES = new Set(['ZIP_ENTRY_LIMIT', 'ZIP_OUTPUT_LIMIT']);

/** One or more opened archives read as a single tree, the first that has a path winning: a resource pack over the
 * game it changes. Paths are relative to each archive's root folder (a pack zipped inside a folder of its own has
 * one). JSON is parsed once per job; the cache goes with the job. */
export class ArchiveLayers {
  constructor(layers, {signal} = {}) {
    this.layers = layers.map(({archive, root = ''}) => ({archive, root}));
    this.signal = signal;
    this.jsonCache = new Map();
    this.text = new TextDecoder('utf-8', {fatal: false});
    this.damaged = []; // paths of files that could not be read (one per file, so bounded by the archive)
  }
  /** The index of the first layer holding `path`, or -1. */
  layerOf(path) {
    for (let i = 0; i < this.layers.length; i++) if (this.layers[i].archive.has(this.layers[i].root + path)) return i;
    return -1;
  }
  has(path) { return this.layerOf(path) >= 0; }
  async read(path) {
    const at = this.layerOf(path);
    if (at < 0) return null;
    this.signal?.throwIfAborted();
    const {archive, root} = this.layers[at];
    try { return await archive.read(root + path, {signal: this.signal}); }
    catch (error) {
      if (!(error instanceof ZipError) || BUDGET_CODES.has(error.code)) throw error;
      this.damaged.push(path);
      return null;
    }
  }
  /** Parsed JSON, or undefined when the file is missing or is not JSON. */
  async json(path) {
    if (this.jsonCache.has(path)) return this.jsonCache.get(path);
    const bytes = await this.read(path);
    const value = bytes ? parseLooseJSON(this.text.decode(bytes)) : undefined;
    this.jsonCache.set(path, value);
    return value;
  }
  /** Names directly or deeply under `prefix` across every layer, relative to it, each once. */
  list(prefix, {extension = '', layer} = {}) {
    const names = new Set();
    this.layers.forEach(({archive, root}, index) => {
      if (layer !== undefined && index !== layer) return;
      const start = root + prefix;
      for (const entry of archive.entries) if (entry.name.startsWith(start) && entry.name.endsWith(extension)) names.add(entry.name.slice(start.length, entry.name.length - extension.length));
    });
    return [...names].sort();
  }
}

/** The folder inside an archive that holds `marker` (a path), when the archive keeps it below a folder of its own:
 * `''` for `assets/minecraft/…` at the top, `MyPack/` for `MyPack/assets/minecraft/…`. Null when absent. */
export function findRoot(archive, marker) {
  let best = null;
  for (const entry of archive.entries) {
    const at = entry.name.indexOf(marker);
    if (at < 0 || (at > 0 && entry.name[at - 1] !== '/')) continue;
    const root = entry.name.slice(0, at);
    if (best === null || root.length < best.length) best = root;
    if (!best) break;
  }
  return best;
}
