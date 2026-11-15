/**
 * The feature workloads (docs/PERFORMANCE.md "Workloads"): the busy scene of `medium` with one of the app's heavier
 * features added, so every scenario can be run on it and its cost compared with plain `medium`. perf/workloads.mjs
 * builds the plain document and hands it here with the workload's spec; each feature changes it in place.
 *
 * Every feature is written as the app's JSON, not authored through the app: a `.json` file opens through the native
 * project path, which keeps every `_styk` field (docs/engine/document.md "No silent loss"), so effects, movieclips,
 * layers and cameras survive as written, and a recipe of app commands would only be a slower way to the same bytes.
 * Like the plain workloads, a feature is deterministic: the same spec gives the same bytes on every machine (what is
 * random comes from the seeded generator perf/workloads.mjs hands in as `next`).
 */
import {deflateSync, crc32} from 'node:zlib';
import {movieclipFigure} from '../src/movieclips.mjs';

const fixed = value => Math.round(value * 1000) / 1000;
/** A stable id of the form the app writes for effects and clips (a version 4 UUID), numbered. */
const uuid = number => `00000000-0000-4000-8000-${number.toString(16).padStart(12, '0')}`;
const rgbInt = ([r, g, b]) => (r << 16) | (g << 8) | b;

// --- Pictures -------------------------------------------------------------------------------------------------------

/** An RGBA picture as PNG bytes: filter 0 on every row, one IDAT, no ancillary chunks. */
export function png(width, height, rgba) {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type, 'latin1'), data]), length = Buffer.alloc(4), check = Buffer.alloc(4);
    length.writeUInt32BE(data.length); check.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, check]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0); header.writeUInt32BE(height, 4); header[8] = 8; header[9] = 6;
  const rows = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) Buffer.from(rgba.buffer, rgba.byteOffset + y * width * 4, width * 4).copy(rows, y * (width * 4 + 1) + 1);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', header), chunk('IDAT', deflateSync(rows, {level: 6})), chunk('IEND', Buffer.alloc(0))]);
}

/**
 * Picture `index` of `size`² pixels: a round shape in the colour `rgb`, shaded from its middle, with bands and a little
 * grain so that it neither compresses to nothing nor to noise (a drawn sprite), transparent outside the shape.
 */
function picture(size, rgb, index, next) {
  const pixels = new Uint8Array(size * size * 4), centre = size / 2, radius = size * .46, bands = 3 + index % 5;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const dx = x - centre, dy = y - centre, distance = Math.hypot(dx, dy) / radius;
      if (distance > 1) continue;
      const shade = 1.15 - distance * .55, band = Math.sin((Math.atan2(dy, dx) + distance * 2) * bands) > .6 ? .75 : 1, grain = (next() - .5) * 10;
      const at = (y * size + x) * 4;
      for (let channel = 0; channel < 3; channel++) pixels[at + channel] = Math.max(0, Math.min(255, Math.round(rgb[channel] * shade * band + 40 * (1 - distance) + grain)));
      // The edge fades over the last few pixels, so the shape is drawn smooth at any scale.
      pixels[at + 3] = Math.round(255 * Math.min(1, (1 - distance) * radius / 3));
    }
  }
  return png(size, size, pixels);
}

/**
 * `sprites`: the last two segments of every limb are pictures (the head included), each figure type with its own set
 * of `pictures / types` pictures of `pictureSize`² pixels. A picture is drawn 3.3 times its segment's length, centred
 * on it, as a sprite drawn over a rig is.
 */
function sprites(document, spec, next) {
  const types = document.figure_types, perType = Math.ceil(spec.pictures / types.length), size = spec.pictureSize;
  types.forEach((type, typeIndex) => {
    const colour = type.segments[0].color_rgb;
    type.image_assets = Array.from({length: perType}, (_, index) => ({
      kind: 'image', asset_index: index, table_index: index, mime_type: 'image/png', width: size, height: size,
      data_url: `data:image/png;base64,${picture(size, colour.map((value, channel) => (value + (index * 47 + channel * 31) % 120) % 256), typeIndex * perType + index, next).toString('base64')}`,
      anchor_start: {x: size * .35, y: size / 2}, anchor_end: {x: size * .65, y: size / 2}, anchor_length: size * .3, anchor_angle_rad: 0,
    }));
    let slot = 0;
    for (const segment of type.segments) {
      const inChain = (segment.segment_id - 1) % spec.chain;
      if (inChain < spec.chain - 2) continue;
      const asset = slot++ % perType;
      Object.assign(segment, {primitive_code: 2, aux_code: 0, flags: 2, segment_type: 'image', segment_kind: 'image', extra_u16: asset, extra_u8_a: 0, extra_u8_b: 0, extra: [asset, 0, 0]});
    }
  });
}

// --- Effects --------------------------------------------------------------------------------------------------------

/** The effects the `effects` workload puts on figures, by figure: [type, its parameters]. Glow and blur are the heavy ones. */
const EFFECTS = [
  ['glow', colour => ({color: rgbInt(colour), radius: 14, intensity: 1.1, mode: 0, spread: 0, falloff: 1, coreColor: 0xffffff, coreMix: .2, blend: 0})],
  ['shadow', () => ({color: 0, radius: 8, offsetX: 8, offsetY: 8, opacity: .5, spread: 0, mode: 0})],
  ['outline', () => ({color: 0x111111, width: 3, opacity: 1, mode: 0, rounded: 1, only: 0})],
  ['tint', colour => ({color: rgbInt(colour.map(value => 255 - value)), mix: .4})],
  ['blur', () => ({mode: 0, radius: 4, angle: 0, centerX: .5, centerY: .5})],
];

/**
 * `effects`: every figure has one effect for the whole animation, as an effect clip (`_styk.vfxClips`, the form the
 * Effects panel writes): glow, shadow, outline, tint and blur in turn, so each is on a fifth of the figures.
 */
function effects(document) {
  const colours = new Map(document.figure_types.map(type => [type.figure_type_id, type.segments[0].color_rgb]));
  const clips = document.keyframes[0].objects.map((object, index) => {
    const [type, params] = EFFECTS[index % EFFECTS.length];
    return {id: uuid(2 * index + 1), name: '', target: {kind: 'figure', uid: object.unique_id}, start: 0, duration: null, offset: 0, enabled: true, strength: 1, fadeIn: 0, fadeOut: 0, includeAttached: false,
      effects: [{version: 2, id: uuid(2 * index + 2), type, enabled: true, params: {effectStrength: 1, ...params(colours.get(object.figure_type_id))}}], keys: {}};
  });
  document._styk.vfxClips = {version: 1, clips};
}

/**
 * The stacks the `effects-heavy` workload puts on figures, by figure: each a list of [type, its parameters], the
 * strength in the parameters. Large radii, a centred outline, glow on both sides, a bloom, three-effect stacks and
 * effects at half strength: what a project that leans on effects draws, where `effects` is mild.
 */
const HEAVY = [
  [['glow', colour => ({color: rgbInt(colour), radius: 48, intensity: 1.2, mode: 0, spread: 6, falloff: 1, coreColor: 0xffffff, coreMix: .2, blend: 0})]],
  [['blur', () => ({mode: 0, radius: 30, angle: 0, centerX: .5, centerY: .5})]],
  [['shadow', () => ({color: 0, radius: 40, offsetX: 14, offsetY: 14, opacity: .6, spread: 0, mode: 0})]],
  [['outline', () => ({color: 0x111111, width: 12, opacity: 1, mode: 2, rounded: 1, only: 0})]],
  [['glow', colour => ({color: rgbInt(colour), radius: 20, intensity: 1, mode: 2, spread: 0, falloff: 1, coreColor: 0xffffff, coreMix: 0, blend: 1})]],
  [['bloom', () => ({threshold: .35, softness: .2, radius: 32, intensity: 1, color: 0xffffff})]],
  [['shadow', () => ({color: 0x202040, radius: 16, offsetX: 6, offsetY: 10, opacity: .5, spread: 2, mode: 0})],
    ['outline', () => ({color: 0xffffff, width: 4, opacity: 1, mode: 0, rounded: 1, only: 0})],
    ['glow', colour => ({effectStrength: .5, color: rgbInt(colour), radius: 24, intensity: 1, mode: 0, spread: 0, falloff: 1.5, coreColor: 0xffffff, coreMix: 0, blend: 0})]],
  [['tint', colour => ({effectStrength: .5, color: rgbInt(colour.map(value => 255 - value)), mix: .6})],
    ['blur', () => ({effectStrength: .5, mode: 0, radius: 8, angle: 0, centerX: .5, centerY: .5})],
    ['glow', colour => ({color: rgbInt(colour), radius: 32, intensity: .9, mode: 0, spread: 4, falloff: 1, coreColor: 0xffffff, coreMix: 0, blend: 2})]],
];

/**
 * `effects-heavy`: every figure has a stack from HEAVY for the whole animation, as an effect clip, and the scene has a
 * clip of its own: a colour grade, a vignette and noise whose evolution is keyed from the first frame to the last, so
 * the grain changes on every frame. Built with the effect versions every release reads (no parameter added since).
 */
function effectsHeavy(document) {
  const colours = new Map(document.figure_types.map(type => [type.figure_type_id, type.segments[0].color_rgb]));
  let id = 1;
  const effect = ([type, params], colour) => {
    const values = params(colour);
    return {version: 2, id: uuid(id++), type, enabled: true, params: {effectStrength: 1, ...values}};
  };
  const clip = (target, effects, keys = {}) => ({id: uuid(id++), name: '', target, start: 0, duration: null, offset: 0, enabled: true, strength: 1, fadeIn: 0, fadeOut: 0, includeAttached: false, effects, keys});
  const clips = document.keyframes[0].objects.map((object, index) => {
    const colour = colours.get(object.figure_type_id);
    return clip({kind: 'figure', uid: object.unique_id}, HEAVY[index % HEAVY.length].map(entry => effect(entry, colour)));
  });
  const scene = [
    effect(['grade', () => ({exposure: .1, contrast: 1.1, saturation: 1.2, temperature: .1, tint: 0, shadows: 0, highlights: 0, gamma: 1})]),
    effect(['vignette', () => ({amount: .5, softness: .6, color: 0, centerX: .5, centerY: .5, roundness: 1, aspect: 1, radius: 1})]),
    effect(['noise', () => ({amount: .08, size: 1, colored: 0, pattern: 0, contrast: 1, softness: 0, seed: 7, phase: 0})]),
  ];
  const last = document.keyframes.reduce((ticks, frame) => ticks + frame.duration_raw, 0);
  const noise = scene[2];
  clips.push(clip({kind: 'scene'}, scene, {[`vfx1:noise:${noise.id}:phase`]: [{tick: 0, value: 0}, {tick: last, value: last}]}));
  document._styk.vfxClips = {version: 1, clips};
}

// --- Generated effects ----------------------------------------------------------------------------------------------

/**
 * `particles`: generated effects of every type running over the busy scene, as effect clips: an aura on six figures for
 * the whole animation, two energy beams, two smoke columns, an explosion on another figure every second (24 ticks), and a
 * scene particle emitter of about 2,000 live particles (50 a frame for 40 frames). Parameters not written take their
 * defaults when the document opens; those written exist under the same names in every version of the app.
 */
function particles(document, spec) {
  const objects = document.keyframes[0].objects, ticks = (spec.keyframes - 1) * spec.hold + 1;
  const clip = (number, target, start, duration, type, params) => ({id: uuid(2 * number + 1), name: '', target, start, duration, offset: 0, enabled: true, strength: 1, fadeIn: 0, fadeOut: 0, includeAttached: false,
    effects: [{version: 2, id: uuid(2 * number + 2), type, enabled: true, params: {effectStrength: 1, seed: 1 + number * 7919 % 65535, ...params}}], keys: {}});
  const figure = slot => ({kind: 'figure', uid: objects[slot % objects.length].unique_id});
  const clips = [];
  // Auras on six figures spread over the grid, styles in turn.
  for (let index = 0; index < 6; index++) clips.push(clip(clips.length, figure(index * 13 + 2), 0, null, 'aura', {style: index % 4, color: [0xffc93c, 0x6fd8ff, 0x8a4dff, 0xffe7a0][index % 4]}));
  // Two beams firing across the stage, from two figures, for most of the animation.
  clips.push(clip(clips.length, figure(20), 4, ticks - 8, 'beam', {style: 0, color: 0x4fd2ff, aimX: .85, aimY: .3}));
  clips.push(clip(clips.length, figure(45), 10, ticks - 16, 'beam', {style: 0, color: 0xff3148, aimX: .15, aimY: .7}));
  // Two smoke columns.
  clips.push(clip(clips.length, figure(33), 0, null, 'smoke', {style: 0, amount: 3}));
  clips.push(clip(clips.length, figure(58), 0, null, 'smoke', {style: 0, amount: 2, wind: 1}));
  // An explosion every second, on figures across the scene.
  for (let start = 0, index = 0; start < ticks; start += 24, index++) clips.push(clip(clips.length, figure(index * 11 + 7), start, 20, 'explosion', {style: 0}));
  // A scene emitter of about 2,000 live particles.
  clips.push(clip(clips.length, {kind: 'scene'}, 0, null, 'particles', {emission: 0, rate: 50, life: 40, variation: 0, look: 1, color: 0xffe08a, size: 3, speed: 4, direction: 90, spread: 30, x: .5, y: .1, shape: 3, radius: 1600}));
  document._styk.vfxClips = {version: 1, clips};
}

// --- Movieclips -----------------------------------------------------------------------------------------------------

/** A figure type that is a movieclip of `clip`, turning about the clip's middle. */
const clipType = (id, name, clip, duration) => movieclipFigure(id, name, clip, {duration, pivot: {x: clip.canvas_width / 2, y: clip.canvas_height / 2}});
/** An instance of a movieclip type on a keyframe: it plays the clip on a loop from `offset` ticks in. */
const instance = (slot, uid, type, x, y, offset) => ({object_slot: slot, unique_id: uid, figure_type_id: type, root_x: fixed(x), root_y: fixed(y), scale: 1, color_override_raw: 0, field28: 0,
  angles: [0], len_flag: 0, lengths: [], bend_flag: 0, bends: [], join: null, _stykMovieclip: {start: 0, end: null, offset, speed: 1, mode: 'loop'}});

/**
 * `movieclips`: the same 80 figures, but inside movieclips two deep. The inner clip animates `figures / 16` figures;
 * the outer clip animates as many again beside one instance of the inner clip; the stage holds 8 instances of the
 * outer clip, each started at its own tick and drifting a little. `build` is perf/workloads.mjs `document`.
 */
function movieclips(document, spec, next, build) {
  const [width, height] = spec.canvas, columns = 4, rows = 2, cellWidth = width / columns, cellHeight = height / rows, each = spec.figures / (columns * rows) / 2;
  const clipSpec = (seed, canvas) => ({...spec, feature: undefined, figures: each, keyframes: 5, hold: 8, canvas, seed});
  const inner = build(clipSpec(11, [cellWidth / 2, cellHeight]));
  const outer = build(clipSpec(12, [cellWidth / 2, cellHeight]));
  const ticks = clip => clip.keyframes.reduce((total, frame) => total + frame.duration_raw, 0);
  // The outer clip shows its own figures on its left half and the inner clip on its right half.
  const innerType = Math.max(...outer.figure_types.map(type => type.figure_type_id)) + 1;
  outer.figure_types.push(clipType(innerType, 'Inner clip', inner, ticks(inner)));
  outer.canvas_width = cellWidth;
  for (const frame of outer.keyframes) {
    const uid = Math.max(...frame.objects.map(object => object.unique_id)) + 1;
    frame.objects.push(instance(frame.objects.length, uid, innerType, cellWidth * .75, cellHeight / 2, 0));
    frame.object_draw_order = frame.objects.map((_, slot) => slot);
    frame.object_draw_order_unique_ids = frame.objects.map(object => object.unique_id);
  }
  const outerTicks = ticks(outer), places = Array.from({length: columns * rows}, () => ({offset: Math.floor(next() * outerTicks), driftX: (next() - .5) * cellWidth * .1, driftY: (next() - .5) * cellHeight * .1, phase: next() * 2 * Math.PI}));
  document.figure_types = [clipType(1, 'Outer clip', outer, outerTicks)];
  document.keyframes.forEach((frame, index) => {
    const time = index / Math.max(1, document.keyframes.length - 1) * 2 * Math.PI;
    frame.objects = places.map((place, slot) => instance(slot, slot + 1, 1, (slot % columns + .5) * cellWidth + Math.sin(time + place.phase) * place.driftX, (Math.floor(slot / columns) + .5) * cellHeight + Math.cos(time + place.phase) * place.driftY, place.offset));
    frame.object_draw_order = frame.objects.map((_, slot) => slot);
    frame.object_draw_order_unique_ids = frame.objects.map(object => object.unique_id);
  });
}

// --- Camera ---------------------------------------------------------------------------------------------------------

/**
 * `camera`: the scene is generated on the workload's `canvas` and the document's canvas is the smaller `shot`, centred in
 * it, so most of the scene is outside the canvas; the camera travels round the scene on every keyframe, showing 0.7 to
 * 1.4 times the canvas and turning a little. Between two keyframes with a camera the app tweens it, so the shot moves
 * on every frame.
 */
function camera(document, spec) {
  const [width, height] = spec.shot, shiftX = (spec.canvas[0] - width) / 2, shiftY = (spec.canvas[1] - height) / 2;
  document.keyframes.forEach((frame, index) => {
    for (const object of frame.objects) { object.root_x = fixed(object.root_x - shiftX); object.root_y = fixed(object.root_y - shiftY); }
    const time = index / Math.max(1, document.keyframes.length - 1) * 2 * Math.PI;
    frame.camera = {is_default: false, x: fixed(Math.cos(time) * shiftX * .8), y: fixed(Math.sin(time) * shiftY * .8), scale: fixed(1.05 + Math.sin(time * 2) * .35), angle_rad: fixed(Math.sin(time) * .08)};
  });
  document.canvas_width = width;
  document.canvas_height = height;
}

// --- Blocks ---------------------------------------------------------------------------------------------------------

/**
 * The blocks of the `blocks` workload's palette: a name, a base colour, how the picture is made, and for an animated block
 * its frames and game ticks a frame. Every picture is drawn here from the seeded generator (no game's art).
 */
const BLOCK_KINDS = [
  ['grass', [92, 150, 64], 'speckle'], ['dirt', [122, 86, 58], 'speckle'], ['stone', [124, 124, 128], 'speckle'], ['deep stone', [78, 78, 88], 'speckle'],
  ['sand', [214, 196, 140], 'speckle'], ['gravel', [136, 128, 124], 'pebbles'], ['ore red', [124, 124, 128], 'ore', [190, 60, 50]], ['ore gold', [124, 124, 128], 'ore', [230, 190, 60]],
  ['ore blue', [124, 124, 128], 'ore', [70, 120, 210]], ['wood', [112, 82, 50], 'rings'], ['leaves', [64, 128, 52], 'leaves'], ['planks', [170, 132, 82], 'planks'],
  ['brick', [150, 72, 58], 'bricks'], ['wall brick', [96, 96, 104], 'bricks'], ['glass', [200, 230, 240], 'glass'],
  ['water', [52, 96, 200], 'waves', null, 8, 2], ['lava', [220, 90, 30], 'waves', null, 4, 6],
];
const BLOCK = 16;

/** One 16 × 16 picture (`frames` of them stacked downwards) of block kind `kind`: the base colour with grain and a pattern. */
function blockPicture([name, rgb, pattern, accent, frames = 1], next) {
  const pixels = new Uint8Array(BLOCK * BLOCK * frames * 4), seeds = Array.from({length: 24}, () => [Math.floor(next() * BLOCK), Math.floor(next() * BLOCK)]);
  for (let frame = 0; frame < frames; frame++) {
    for (let y = 0; y < BLOCK; y++) {
      for (let x = 0; x < BLOCK; x++) {
        let shade = 1 + (next() - .5) * .22, alpha = 255, colour = rgb;
        if (pattern === 'pebbles' && ((x * 7 + y * 3) % 5 === 0)) shade *= .7;
        if (pattern === 'ore' && seeds.slice(0, 6).some(([sx, sy]) => Math.abs(sx - x) + Math.abs(sy - y) < 2)) colour = accent;
        if (pattern === 'rings' && (x === 0 || x === BLOCK - 1 || x % 5 === 2)) shade *= .8;
        if (pattern === 'leaves') { alpha = next() < .18 ? 0 : 255; shade *= .8 + next() * .4; }
        if (pattern === 'planks' && y % 4 === 0) shade *= .72;
        if (pattern === 'bricks' && (y % 4 === 0 || (x + (Math.floor(y / 4) % 2) * 4) % 8 === 0)) shade *= .62;
        if (pattern === 'glass') { alpha = (x === 0 || y === 0 || x === BLOCK - 1 || y === BLOCK - 1 || x === y) ? 255 : 40; }
        if (pattern === 'waves') { shade *= 1 + Math.sin((x + y * .6 + frame * 2) * .8) * .18; alpha = name === 'water' ? 190 : 255; }
        const at = ((frame * BLOCK + y) * BLOCK + x) * 4;
        for (let channel = 0; channel < 3; channel++) pixels[at + channel] = Math.max(0, Math.min(255, Math.round(colour[channel] * shade)));
        pixels[at + 3] = alpha;
      }
    }
  }
  return {png: png(BLOCK, BLOCK * frames, pixels), pixels};
}

/** The mean colour of a picture's first frame, RGBA, as the app stores it with a block (`mean`). */
function meanColour(pixels) {
  const sum = [0, 0, 0, 0], count = BLOCK * BLOCK;
  for (let at = 0; at < count * 4; at += 4) {
    const alpha = pixels[at + 3] / 255;
    for (let channel = 0; channel < 3; channel++) sum[channel] += pixels[at + channel] * alpha;
    sum[3] += pixels[at + 3];
  }
  const alpha = sum[3] / count / 255;
  return [...[0, 1, 2].map(channel => Math.round(alpha ? sum[channel] / count / alpha : 0)), Math.round(alpha * 255)];
}

/** The cells of a `width` × `height` world, row by row, from `cellAt(x, y)`. */
function grid(width, height, cellAt) {
  const cells = new Uint16Array(width * height);
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) cells[y * width + x] = cellAt(x, y);
  return cells;
}

/** A world of `width` × `height` cells (`grid`) as its stored chunks: `at` (chunk x, y in rows then columns) and `cells` (4,096 numbers a chunk). */
function storedWorld(width, height, cells) {
  const at = [], chunks = [];
  for (let cy = 0; cy * 64 < height; cy++) {
    for (let cx = 0; cx * 64 < width; cx++) {
      const values = new Array(4096).fill(0);
      let filled = 0;
      for (let y = 0; y < 64 && cy * 64 + y < height; y++) {
        for (let x = 0; x < 64 && cx * 64 + x < width; x++) {
          const value = cells[(cy * 64 + y) * width + cx * 64 + x];
          values[y * 64 + x] = value;
          filled += value ? 1 : 0;
        }
      }
      if (filled) { at.push(cx, cy); chunks.push(values); }
    }
  }
  return {at, cells: chunks};
}

/**
 * `blocks`: the busy scene in front of a world of blocks. A ground layer holds a `world[0]` × `world[1]` world of generated
 * terrain (grass, dirt, stone with ores, caves, trees, a lake of animated water and a pool of animated lava) with `keys` keys,
 * each the world before it with one chunk dug into or built on (the play plane); behind it a wall layer of bricks, darkened,
 * with parallax. Cells are 48 units (the canvas height over 22.5, the app's default), so the canvas shows 40 by 22 cells and the
 * world reaches far past it on both sides. The pictures are made here (16 × 16, the water and lava animated).
 */
function blocks(document, spec, next) {
  const [width, height] = spec.canvas, [cellsX, cellsY] = spec.world, cell = Math.round(height / 22.5);
  const origin = {x: Math.round(width / 2 - cellsX * cell / 2), y: Math.round(height * .62 - cellsY * .55 * cell)};
  const palette = BLOCK_KINDS.map((kind, index) => {
    const {png: bytes, pixels} = blockPicture(kind, next), [name, , , , frames = 1, frametime = 1] = kind;
    return {id: `perf:${name.replace(/ /g, '-')}`, name: name[0].toUpperCase() + name.slice(1), data_url: `data:image/png;base64,${bytes.toString('base64')}`,
      frames, frametime, ...(index === BLOCK_KINDS.length - 1 ? {order: [0, 1, 2, 3, 2, 1]} : {}), mean: meanColour(pixels)};
  });
  const value = name => BLOCK_KINDS.findIndex(kind => kind[0] === name) + 1;
  // The surface: a sum of slow waves; a lake where it dips, caves as worms of air, trees on the grass.
  const waves = Array.from({length: 4}, (_, index) => ({length: 60 + next() * 240 / (index + 1), phase: next() * 2 * Math.PI, height: 18 / (index + 1)}));
  const surface = Array.from({length: cellsX}, (_, x) => Math.round(cellsY * .55 + waves.reduce((sum, w) => sum + Math.sin(x / w.length * 2 * Math.PI + w.phase) * w.height, 0)));
  const lake = Math.round(cellsY * .55 + 14), trees = new Set(Array.from({length: Math.round(cellsX / 24)}, () => Math.floor(next() * cellsX)));
  const caves = Array.from({length: Math.round(cellsX / 80)}, () => ({x: next() * cellsX, y: cellsY * (.7 + next() * .2), length: 40 + next() * 90, tilt: (next() - .5) * .6, radius: 2 + next() * 2.5}));
  const ground = (x, y) => {
    const top = surface[x];
    if (y < top) {
      if (y >= lake && top > lake) return value('water');
      for (let t = -2; t <= 2; t++) {
        if (!trees.has(x + t)) continue;
        const base = surface[x + t] ?? top;
        if (t === 0 && y >= base - 5) return value('wood');
        if (y >= base - 9 && y < base - 3 && Math.abs(t) + Math.abs(y - (base - 7)) < 4) return value('leaves');
      }
      return 0;
    }
    if (y >= cellsY - 3) return value('deep stone');
    for (const cave of caves) {
      const along = (x - cave.x) / cave.length;
      if (along < 0 || along > 1) continue;
      if (Math.abs(y - (cave.y + Math.sin(along * Math.PI * 2) * 6 + (x - cave.x) * cave.tilt)) < cave.radius) return y > cellsY * .85 ? value('lava') : 0;
    }
    if (y === top) return top >= lake ? value('sand') : value('grass');
    if (y < top + 4) return top >= lake ? value('sand') : value('dirt');
    const roll = next();
    if (roll < .012) return value('ore red');
    if (roll < .018) return value('ore gold');
    if (roll < .022) return value('ore blue');
    if (roll < .05) return value('gravel');
    return y > cellsY * .8 ? value('deep stone') : value('stone');
  };
  const wall = (x, y) => (y >= surface[x] + 2 && y < cellsY - 3 ? value('wall brick') : 0);
  // Each key edits one chunk of the world before it: a room of planks and glass dug into the ground, or a tower built on it.
  const edits = Array.from({length: spec.keys - 1}, (_, index) => ({x: 40 + Math.floor((index + .5) / (spec.keys - 1) * (cellsX - 80)), build: index % 2 === 0}));
  const apply = (cells, edit) => {
    const top = surface[edit.x];
    for (let x = edit.x - 5; x <= edit.x + 5; x++) {
      for (let y = 0; y < cellsY; y++) {
        const side = Math.abs(x - edit.x) === 5;
        if (edit.build && y < top && y >= top - 10) cells[y * cellsX + x] = side || y === top - 10 ? value('brick') : (y % 3 === 0 ? value('glass') : 0);
        if (!edit.build && y > top + 2 && y <= top + 9) cells[y * cellsX + x] = side || y === top + 9 ? value('planks') : 0;
      }
    }
  };
  const ticks = document.keyframes.reduce((sum, frame) => sum + frame.duration_raw, 0), every = Math.max(1, Math.floor(ticks / spec.keys));
  // Layer ids are `layer-<n>` (src/layers.mjs): the figures 1, the ground 2, the wall 3.
  const [FIGURES, GROUND, WALL] = ['layer-1', 'layer-2', 'layer-3'];
  const firstCarrier = Math.max(...document.figure_types.map(type => type.figure_type_id)) + 1000, carrierUid = {[GROUND]: 90001, [WALL]: 90002};
  const carrier = (id, world) => ({figure_type_id: id, name: 'Blocks', segment_count: 1, segments: [{segment_id: 1, parent_id: 0, length: 1, angle_rad: 0, thickness: 0, bend_rad: 0, primitive_code: 2,
    segment_type: 'image', segment_kind: 'image', extra_u16: 0, extra_u8_a: 0, extra_u8_b: 0, aux_code: 0, flags: 2, color_rgb: [0, 0, 0], transparency: 0, visible: true, z_order: 0}], polyfills: [],
    image_assets: [{asset_index: 0, width: 1, height: 1, display_width: 1, display_height: 1, data_url: EMPTY_PIXEL}], text_assets: [], _styk: {blocks: {version: 1, world}}});
  const source = (frameId, uid, type) => ({duration_raw: 1, background_id: 0, background_id_b: 0, background_mix: 0, camera: {is_default: true, x: 0, y: 0, scale: 1, angle_rad: 0},
    objects: [{object_slot: 0, unique_id: uid, figure_type_id: type, root_x: 0, root_y: 0, scale: 1, color_override_raw: 0, field28: 0, angles: [0], len_flag: 0, lengths: [], bend_flag: 0, bends: [], join: null}],
    object_draw_order: [0], object_draw_order_unique_ids: [uid], _styk: {frameId}});
  const worlds = {}, frameSources = {}, groundKeys = [], cells = grid(cellsX, cellsY, ground);
  let nextCell = 10;
  for (let key = 0; key < spec.keys; key++) {
    const id = `world-${key + 1}`, frameId = `frame-ground-${key + 1}`, type = firstCarrier + key;
    if (key > 0) apply(cells, edits[key - 1]);
    worlds[id] = {version: 1, layer: GROUND, ...storedWorld(cellsX, cellsY, cells)};
    document.figure_types.push(carrier(type, id));
    frameSources[frameId] = source(frameId, carrierUid[GROUND], type);
    groundKeys.push({id: `cell-${nextCell++}`, tick: key * every, interpolation: 'constant', value: {frameId}, empty: false});
  }
  const wallType = firstCarrier + spec.keys, wallWorld = `world-${spec.keys + 1}`;
  worlds[wallWorld] = {version: 1, layer: WALL, ...storedWorld(cellsX, cellsY, grid(cellsX, cellsY, wall))};
  document.figure_types.push(carrier(wallType, wallWorld));
  frameSources['frame-wall-1'] = source('frame-wall-1', carrierUid[WALL], wallType);
  const blocksOf = (darken, tint) => ({version: 1, cell, origin, shade: {darken, tint}});
  const assignments = Object.fromEntries(Object.entries(carrierUid).map(([layer, uid]) => [uid, layer]));
  const visible = {visible: true, locked: false};
  // The last layer of `order` is drawn last, in front: the wall behind the ground, the figures in front of both.
  document._styk.layers = {version: 1, nextId: 4, order: [WALL, GROUND, FIGURES], assignments, defaultLayerId: FIGURES, activeId: FIGURES,
    byId: {[FIGURES]: {name: 'Figures', ...visible}, [GROUND]: {name: 'Ground', ...visible, blocks: blocksOf(0, null)},
      [WALL]: {name: 'Wall', ...visible, blocks: blocksOf(.45, '#8090a0'), parallax: {enabled: true, linked: true, x: .6, y: .6, reference: {x: 0, y: 0}}}},
    fixed: {scene: visible, camera: visible}};
  const imported = id => ({end: ticks, keys: [{id, tick: 0, sourceTick: 0, interpolation: 'linear'}]});
  document._styk.layerSheet = {version: 1, duration: ticks, nextId: nextCell + 1, tracks: {scene: imported('cell-1'), camera: imported('cell-2'), [FIGURES]: {...imported('cell-3'), keys: [{...imported('cell-3').keys[0], empty: false}]},
    [GROUND]: {end: ticks, keys: groundKeys}, [WALL]: {end: ticks, keys: [{id: 'cell-4', tick: 0, interpolation: 'constant', value: {frameId: 'frame-wall-1'}, empty: false}]}}};
  document._styk.frameSources = frameSources;
  document._styk.blockPalette = palette;
  document._styk.blockWorlds = worlds;
}

/** A transparent pixel: the picture of a carrier. */
const EMPTY_PIXEL = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=';

// --- Text and shapes ------------------------------------------------------------------------------------------------

/**
 * Glyphs of a seven-segment display, enough for figure labels: the segments of each character (a top, b top right,
 * c bottom right, d bottom, e bottom left, f top left, g middle), drawn as bars in a 6 × 10 cell above the baseline.
 */
const SEVEN = {A: 'abcefg', E: 'adefg', L: 'def', P: 'abefg', R: 'eg', Y: 'bcdfg', 0: 'abcdef', 1: 'bc', 2: 'abdeg', 3: 'abcdg', 4: 'bcfg', 5: 'acdfg', 6: 'acdefg', 7: 'abc', 8: 'abcdefg', 9: 'abcdfg'};
const BARS = {a: [1, -10, 4, 1.2], b: [4, -10, 1.2, 5], c: [4, -5, 1.2, 5], d: [1, -1.2, 4, 1.2], e: [0, -5, 1.2, 5], f: [0, -10, 1.2, 5], g: [1, -5.6, 4, 1.2]};
const GLYPH_ADVANCE = 7;
function glyph(character) {
  const path = [...SEVEN[character]].map(bar => { const [x, y, w, h] = BARS[bar]; return `M${x} ${y} L${fixed(x + w)} ${y} L${fixed(x + w)} ${fixed(y + h)} L${x} ${fixed(y + h)} Z`; }).join(' ');
  return {svg_path: path, bounds: {left: 0, top: -10, right: 5.2, bottom: 0}};
}
/** A text asset of `text` (characters of SEVEN and spaces), one glyph per distinct character, placed left to right. */
function textAsset(text) {
  const characters = [...new Set(text.replace(/ /g, ''))], placements = [];
  [...text].forEach((character, index) => { if (character !== ' ') placements.push({character_index: index, glyph_index: characters.indexOf(character), visible: true, x: index * GLYPH_ADVANCE, y: 0}); });
  return {kind: 'text', asset_index: 0, table_index: 0, font_name: 'Seven segments', text, alignment: 0, bounds: {left: 0, bottom: 0, width: text.length * GLYPH_ADVANCE, height: 10},
    glyphs: characters.map(glyph), placements};
}

/**
 * `text`: every figure carries a label ("PLAYER 1" to "PLAYER 6", by figure type) in place of its head, as a text
 * segment as long as the label is wide, held level on every keyframe so it reads.
 */
function text(document, spec) {
  const head = spec.chain;
  for (const type of document.figure_types) {
    const asset = textAsset(`PLAYER ${type.figure_type_id}`);
    type.text_assets = [asset];
    Object.assign(type.segments[head - 1], {primitive_code: 5, aux_code: 0, flags: 5, segment_type: 'text', segment_kind: 'text', length: asset.bounds.width, thickness: 10, extra_u16: 0, extra_u8_a: 0, extra_u8_b: 0, extra: [0, 0, 0]});
  }
  for (const frame of document.keyframes) for (const object of frame.objects) object.angles[head - 1] = 0;
}

/**
 * `shapes`: every figure has filled polygons over its joints (a figure's `polyfills`): one per limb from the origin
 * along the limb and back, which curls and is concave, and one through the tips of the limbs; half transparent.
 */
function shapes(document, spec) {
  const limbs = Math.ceil(spec.segments / spec.chain);
  for (const type of document.figure_types) {
    const colour = type.segments[0].color_rgb.map(value => Math.round(value + (255 - value) * .45)), fills = [];
    for (let limb = 0; limb < limbs; limb++) {
      const ids = Array.from({length: Math.min(spec.chain, spec.segments - limb * spec.chain)}, (_, index) => limb * spec.chain + index + 1);
      fills.push({polyfill_id: limb + 1, segment_ids: [0, ...ids], color_rgb: colour, alpha_raw: 90, z_order: 0});
    }
    fills.push({polyfill_id: limbs + 1, segment_ids: Array.from({length: limbs}, (_, limb) => Math.min(spec.segments, (limb + 1) * spec.chain)), color_rgb: colour, alpha_raw: 140, z_order: 0});
    type.polyfills = fills;
  }
}

// --- Box figures ----------------------------------------------------------------------------------------------------

/**
 * The twelve parts of a `blocks-characters` figure (the box model's form, docs/engine/boxes.md): a body, a head with a second
 * layer, arms and legs of two parts each, and a hand at the end of each arm (a node). Texels, +Y up, +Z the front, the origin at
 * the hips as a game-art reader puts it (docs/BLOCKS.md, "A model made for posing"); each cube's
 * pictures in the box layout at `uv` of a 64 × 64 texture: the head and its second layer along the top, the body and its second
 * layer in the middle, the eight limb parts in two columns.
 */
const BOX_PARTS = (() => {
  const limb = (id, parent, x, top, uv) => ({id, parent, pivot: [x, top, 0], end: [x, top - 6, 0], cubes: [{origin: [x - 2, top - 6, -2], size: [4, 6, 4], uv}]});
  return [
    {id: 'body', parent: null, pivot: [0, 0, 0], end: [0, 12, 0], cubes: [{origin: [-4, 0, -2], size: [8, 12, 4], uv: [16, 16]}, {origin: [-4, 0, -2], size: [8, 12, 4], uv: [16, 32], layer: 1}]},
    {id: 'head', parent: 'body', pivot: [0, 12, 0], end: [0, 20, 0], cubes: [{origin: [-4, 12, -4], size: [8, 8, 8], uv: [0, 0]}, {origin: [-4, 12, -4], size: [8, 8, 8], uv: [32, 0], layer: 1}]},
    limb('rightArm', 'body', -6, 12, [0, 16]), limb('rightForearm', 'rightArm', -6, 6, [0, 26]),
    {id: 'rightHand', parent: 'rightForearm', node: true, pivot: [-6, 0, 0], end: [-6, 0, 0], cubes: []},
    limb('leftArm', 'body', 6, 12, [40, 16]), limb('leftForearm', 'leftArm', 6, 6, [40, 26]),
    {id: 'leftHand', parent: 'leftForearm', node: true, pivot: [6, 0, 0], end: [6, 0, 0], cubes: []},
    limb('rightThigh', null, -2, 0, [0, 36]), limb('rightShin', 'rightThigh', -2, -6, [0, 46]),
    limb('leftThigh', null, 2, 0, [40, 36]), limb('leftShin', 'leftThigh', 2, -6, [40, 46]),
  ];
})();

/** The box layout (docs/engine/boxes.md): each face's picture `[u, v, w, h]` of a cube of `size` at `uv`. */
function boxLayout([u, v], [w, h, d]) {
  return {top: [u + d, v, w, d], bottom: [u + d + w, v, w, d], right: [u, v + d, d, h], front: [u + d, v + d, w, h], left: [u + d + w, v + d, d, h], back: [u + 2 * d + w, v + d, w, h]};
}

/**
 * Skin `index`: every part in a colour of its own with a little grain, its faces lighter on top and darker below; the second
 * layer of the head has ink on the top and the upper rows of the front only (a fringe), that of the body none at all (most
 * skins leave it empty).
 */
function boxSkin(index, next) {
  const pixels = new Uint8Array(64 * 64 * 4), base = (index * 67) % 360;
  BOX_PARTS.forEach((part, at) => {
    const hue = (base + at * 29) % 360, rgb = [0, 120, 240].map(offset => Math.round(127 + 100 * Math.cos((hue - offset) * Math.PI / 180)));
    for (const cube of part.cubes) {
      if (cube.layer === 1 && part.id !== 'head') continue;
      for (const [face, [u, v, w, h]] of Object.entries(boxLayout(cube.uv, cube.size))) {
        if (cube.layer === 1 && face !== 'front' && face !== 'top') continue;
        const shade = face === 'top' ? 1.15 : face === 'bottom' ? .7 : face === 'front' ? 1 : .9;
        for (let y = v; y < v + h; y++) {
          for (let x = u; x < u + w; x++) {
            if (cube.layer === 1 && face === 'front' && y > v + 2) continue;
            const at = (y * 64 + x) * 4, grain = (next() - .5) * 24;
            for (let channel = 0; channel < 3; channel++) pixels[at + channel] = Math.max(0, Math.min(255, Math.round(rgb[channel] * shade + grain)));
            pixels[at + 3] = 255;
          }
        }
      }
    }
  });
  return png(64, 64, pixels);
}

/**
 * A box figure type of the parts above drawing `skin`, `unit` scene units a texel, as `styk_eval::boxes::figure_from_model` makes
 * one of a model: segment `i + 1` for part `i`, each segment's `_stykBox` the part without its id and parent, its stored angle its
 * rest direction seen from the front (every bone here is upright: up or down) and its length the bone's.
 */
function boxFigure(id, skin, unit) {
  const position = new Map(BOX_PARTS.map((part, at) => [part.id, at]));
  const segments = BOX_PARTS.map((part, at) => {
    const image = part.cubes.length > 0, {id: name, parent, ...stored} = part, bone = part.end[1] - part.pivot[1];
    return {segment_id: at + 1, parent_id: parent === null ? 0 : position.get(parent) + 1, length: fixed(Math.abs(bone) * unit), angle_rad: fixed(bone > 0 || !image ? -Math.PI / 2 : Math.PI / 2),
      thickness: 0, bend_rad: 0, primitive_code: image ? 2 : 0, segment_type: image ? 'image' : 'line', segment_kind: image ? 'image' : 'line', ...(image ? {extra_u16: 0, extra_u8_a: 0, extra_u8_b: 0} : {}),
      aux_code: 0, flags: image ? 2 : 0, color_rgb: [0, 0, 0], transparency: 0, visible: image, z_order: at + 1, name, _stykBox: stored};
  });
  return {figure_type_id: id, name: `Box character ${id}`, segment_count: segments.length, segments, polyfills: [], text_assets: [],
    image_assets: [{kind: 'image', asset_index: 0, table_index: 0, mime_type: 'image/png', width: 64, height: 64, data_url: `data:image/png;base64,${skin.toString('base64')}`}],
    _styk: {box: {version: 1, unit, steps: 16, texture: {w: 64, h: 64}}}};
}

/**
 * `boxes`: every figure is a box character of twelve parts (`BOX_PARTS`) wearing one of `spec.skins` generated skins, walking:
 * arms and legs swing, forearms and shins bend, the body and the head nod, each figure in its own view of sixteen (a quarter of
 * them turn a quarter round every four keys, a third turn their head a step). Every bone is upright, so its rest direction is up
 * or down in every view, and a pose's stored angle is that plus the part's swing (docs/engine/boxes.md, "A swing").
 */
function boxes(document, spec, next) {
  const [width, height] = spec.canvas, columns = Math.ceil(Math.sqrt(spec.figures * width / height)), rows = Math.ceil(spec.figures / columns);
  const cell = Math.min(width / columns, height / rows), unit = fixed(cell * .7 / 32);
  document.figure_types = Array.from({length: spec.skins}, (_, index) => boxFigure(index + 1, boxSkin(index, next), unit));
  const up = -Math.PI / 2, down = Math.PI / 2, at = new Map(BOX_PARTS.map((part, index) => [part.id, index]));
  const actors = Array.from({length: spec.figures}, (_, index) => ({uid: index + 1, type: index % spec.skins + 1, facing: (index * 7 % 16) * 22.5, turns: index % 4 === 0, head: index % 3 === 0 ? 22.5 : 0,
    x: (index % columns + .5) * width / columns, y: (Math.floor(index / columns) + .5) * height / rows + 4 * unit, phase: next() * 2 * Math.PI, stride: .35 + next() * .3}));
  document.keyframes.forEach((frame, key) => {
    const time = key / Math.max(1, document.keyframes.length - 1) * 4 * Math.PI;
    frame.objects = actors.map((actor, slot) => {
      const step = time + actor.phase, swing = Math.sin(step) * actor.stride, knee = Math.max(0, Math.sin(step + Math.PI / 2)) * .5, other = Math.max(0, Math.sin(step - Math.PI / 2)) * .5;
      const angles = new Array(BOX_PARTS.length), set = (part, angle) => { angles[at.get(part)] = fixed(angle); };
      set('body', up + Math.sin(step * 2) * .03);
      set('head', up + Math.sin(step * 2) * .06);
      set('rightArm', down - swing); set('rightForearm', down - swing - .25); set('rightHand', up - swing - .25);
      set('leftArm', down + swing); set('leftForearm', down + swing - .25); set('leftHand', up + swing - .25);
      set('rightThigh', down + swing); set('rightShin', down + swing - knee);
      set('leftThigh', down - swing); set('leftShin', down - swing - other);
      const facing = (actor.facing + (actor.turns ? Math.floor(key / 4) * 90 : 0)) % 360;
      return {object_slot: slot, unique_id: actor.uid, figure_type_id: actor.type, root_x: fixed(actor.x + Math.sin(time * .5 + actor.phase) * cell * .1), root_y: fixed(actor.y), scale: 1,
        color_override_raw: 0, field28: 0, angles, len_flag: 0, lengths: [], bend_flag: 0, bends: [], join: null, _stykBox: {facing, parts: actor.head ? {2: {turn: actor.head}} : {}}};
    });
    frame.object_draw_order = frame.objects.map((_, slot) => slot);
    frame.object_draw_order_unique_ids = frame.objects.map(object => object.unique_id);
  });
}

/**
 * The features by name: `apply(document, spec, next, build)` changes the plain document in place; `measure(spec)` is
 * what reports say the workload holds beyond figures and frames. `version` is part of a generated file's name: change
 * it when a feature's output changes, so no old file is taken for the new one.
 */
export const FEATURES = Object.freeze({
  sprites: {version: 1, apply: sprites,
    measure: spec => ({pictures: spec.pictures, picturePixels: spec.pictures * spec.pictureSize ** 2, picturesPerFrame: spec.figures * 2 * Math.ceil(spec.segments / spec.chain)})},
  effects: {version: 1, apply: effects, measure: spec => ({effects: spec.figures, effectTypes: EFFECTS.map(([type]) => type)})},
  'effects-heavy': {version: 1, apply: effectsHeavy, measure: spec => ({
    effects: Array.from({length: spec.figures}, (_, index) => HEAVY[index % HEAVY.length].length).reduce((a, b) => a + b, 0), sceneEffects: 3,
    effectTypes: [...new Set(HEAVY.flat().map(([type]) => type))].sort()})},
  particles: {version: 1, apply: particles, measure: spec => ({auras: 6, beams: 2, smoke: 2, explosions: Math.ceil(((spec.keyframes - 1) * spec.hold + 1) / 24), sceneParticles: 2000})},
  movieclips: {version: 1, apply: movieclips, measure: () => ({clips: 2, clipInstances: 8, clipDepth: 2})},
  camera: {version: 1, apply: camera, measure: spec => ({scene: spec.canvas, canvas: spec.shot, cameraKeys: spec.keyframes})},
  text: {version: 1, apply: text, measure: spec => ({labels: spec.figures, glyphsPerFrame: spec.figures * 7})},
  shapes: {version: 1, apply: shapes, measure: spec => ({fillsPerFrame: spec.figures * (Math.ceil(spec.segments / spec.chain) + 1)})},
  boxes: {version: 2, apply: boxes, measure: spec => ({skins: spec.skins, parts: spec.figures * BOX_PARTS.length, cubes: spec.figures * BOX_PARTS.reduce((total, part) => total + part.cubes.length, 0)})},
  blocks: {version: 2, apply: blocks, measure: spec => ({worldCells: spec.world[0] * spec.world[1], blockKeys: spec.keys, blocks: BLOCK_KINDS.length})},
});

