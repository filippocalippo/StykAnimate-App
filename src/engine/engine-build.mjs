/**
 * Build Figure's helpers in the engine that need no open document (styk_wasm::build): the rig examples' documents
 * (styk_edit::rig_examples) and the closed shapes of a figure's outline that the bucket fills (styk_edit::fill). Plain
 * synchronous calls into the engine module the page loaded (engine.mjs).
 */
import {FillRegions, fill_at, rig_examples, rig_example_document} from './pkg/styk_engine.js';
import {messageError} from '../localized-error.mjs';

let gallery = null;

/** The sixteen examples of the gallery, in its order, as `{id, name, description?, control}` (`control`: the 1-based segment to try first). */
export function rigExamples() {
  return gallery ??= Object.freeze(JSON.parse(rig_examples()).map(example => Object.freeze(example)));
}

/**
 * A new document of the example `id`: a gallery example or one of the constraint rigs the tests and benchmarks open
 * (`sliding-carriage`, `articulated-piston`, `telescoping-panels`, `flexing-muscle`, `stretchy-mouth`,
 * `nested-curve-controls`). Each call returns a document of its own. Throws for an id no example has.
 */
export function rigExampleDocument(id) {
  const text = rig_example_document(String(id));
  if (text === undefined) throw messageError(new Error(''), "errors.rigExamples.unknownRigExample", {});
  return JSON.parse(text);
}

/**
 * What the fill reads of an evaluated outline, packed for styk_wasm::build: per segment whether it shows, its primitive
 * code, parent and own ids, its ends and its points (-1 for none).
 */
function packStrokes(geometry) {
  let words = 0;
  for (const segment of geometry.segments) words += 9 + (segment.points ? segment.points.length * 2 : 0);
  const packed = new Float64Array(words);
  let at = 0;
  for (const {seg, start, end, points} of geometry.segments) {
    const code = seg.primitive_code ?? 0;
    packed.set([seg.visible === false ? 0 : 1, typeof code === 'number' ? code : NaN, seg.parent_id, seg.segment_id,
      start.x, start.y, end.x, end.y, points ? points.length : -1], at);
    at += 9;
    if (points) for (const point of points) { packed[at++] = point.x; packed[at++] = point.y; }
  }
  return packed;
}

/** The shapes of the one outline asked about last: the bucket asks about the selected figure's on every move. */
let held = null;

function shapesOf(geometry) {
  if (held?.geometry === geometry) return held;
  held?.shapes.free();
  held = {geometry, shapes: new FillRegions(packStrokes(geometry)), decoded: []};
  return held;
}

function shape(entry, index) {
  if (entry.decoded[index]) return entry.decoded[index];
  const words = entry.shapes.region(index), count = words[0], points = [];
  for (let i = 2 + count; i < words.length; i += 2) points.push({x: words[i], y: words[i + 1]});
  return entry.decoded[index] = {ids: Array.from(words.subarray(1, 1 + count)), points, area: words[1 + count]};
}

/** Every closed shape the outline `geometry` (an object of the evaluated frame) encloses, smallest first: `{ids, points, area}`. */
export function enclosedRegions(geometry) {
  if (!geometry) return [];
  const entry = shapesOf(geometry);
  return Array.from({length: entry.shapes.count()}, (_, index) => shape(entry, index));
}

/** The shape the bucket fills at `point` (the smallest enclosing it), or null when the point is in no closed shape. */
export function bucketRegion(geometry, point) {
  if (!geometry) return null;
  const entry = shapesOf(geometry), index = entry.shapes.at(point.x, point.y);
  return index < 0 ? null : shape(entry, index);
}

/** The fill of `geometry` a click at `point` picks (the top one that is neither culled nor transparent), or null. */
export function pickFigureFill(geometry, point) {
  const polygons = geometry?.polys ?? [];
  if (!polygons.length) return null;
  let words = 0;
  for (const polygon of polygons) words += 4 + polygon.points.length * 2;
  const packed = new Float64Array(words);
  let at = 0;
  for (const polygon of polygons) {
    packed.set([polygon.culled ? 1 : 0, Number(polygon.alpha), Number(polygon.z), polygon.points.length], at);
    at += 4;
    for (const p of polygon.points) { packed[at++] = p.x; packed[at++] = p.y; }
  }
  const index = fill_at(packed, point.x, point.y);
  return index < 0 ? null : polygons[index];
}
