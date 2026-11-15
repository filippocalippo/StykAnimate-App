/**
 * Block layers: moving around a world far larger than the canvas (the `blocks-world` workload, perf/workload-features.mjs).
 */

/** The scene rectangle the workload's world covers, as the generator places it: `{x, y, width, height}`. */
function worldRect(spec) {
  const [width, height] = spec.canvas, [cellsX, cellsY] = spec.world, cell = Math.round(height / 22.5);
  return {x: Math.round(width / 2 - cellsX * cell / 2), y: Math.round(height * .62 - cellsY * .55 * cell), width: cellsX * cell, height: cellsY * cell};
}

export const panFar = {
  id: 'blocks.pan-far', area: 'blocks', title: 'Pan over a whole world of blocks', kind: 'gesture',
  description: 'Zooms out until the whole block world (2,000 cells across) fits the stage, so every chunk is on show and each cell is about a pixel '
    + '(drawn in its block\'s mean colour), then drags with the middle button round a circle for 1.5 s.',
  when: context => (context.workload.feature === 'blocks' ? null : 'the document has no block layer'),
  async setup(context) {
    const {width, height, centre} = await context.stage();
    const world = worldRect(context.workload), scale = Math.min(width / world.width, height / world.height) * .95;
    // The view puts scene point p at stage point p × scale + (x, y): the world's middle at the stage's middle.
    return {view: {scale, x: width / 2 - (world.x + world.width / 2) * scale, y: height / 2 - (world.y + world.height / 2) * scale}, centre, radius: Math.min(160, height / 4)};
  },
  async run(context, state) {
    await context.request('view', state.view);
    await context.settle();
    await context.input.stroke(context.paths.circle({x: state.centre.x - state.radius, y: state.centre.y}, state.radius), {durationMs: 1500, button: 'middle'});
  },
};

/** What a paint stroke costs: the session's step (`updateBlockPaint`), the commit, and what was published meanwhile (nothing). */
const PAINT_METRICS = {
  'paint.step': {title: 'A paint step in the session (median)', unit: 'ms', better: 'lower', digits: 2},
  'paint.step-max': {title: 'The slowest paint step in the session', unit: 'ms', better: 'lower', digits: 2},
  'paint.commit': {title: 'The commit, carried into the later keys', unit: 'ms', better: 'lower', digits: 1},
  'paint.published': {title: 'Publications while the stroke was drawn', unit: '', better: 'lower', digits: 0},
};

export const paint = {
  id: 'blocks.paint', area: 'blocks', title: 'Paint a stroke of blocks', kind: 'gesture',
  description: 'A Place stroke of stone across the sky of the ground layer for 1.5 s, one paint step a frame (`beginBlockPaint`, `updateBlockPaint`), '
    + 'drawn from the session\'s draft, then committed: one entry, carried into the nineteen later keys. The steps are the editor\'s calls, as the '
    + 'Place tool will make them (the interface\'s tool is not built yet).',
  when: context => (context.workload.feature === 'blocks' ? null : 'the document has no block layer'),
  metrics: PAINT_METRICS,
  async run(context) {
    const result = await context.evaluate(async () => {
      const {styk} = globalThis, editor = styk.editor, frame = () => new Promise(resolve => requestAnimationFrame(resolve));
      const revision = editor.revision, steps = [];
      editor.beginBlockPaint({layer: 'layer-2', tool: 'place', block: 3});
      const started = performance.now();
      let last = [200, 420];
      for (let at = 1; performance.now() - started < 1500; at++) {
        const next = [200 + at * 24, 420 + Math.sin(at / 6) * 60];
        const begun = performance.now();
        editor.updateBlockPaint({points: [last, next]});
        steps.push(performance.now() - begun);
        styk.requestRender();
        last = next;
        await frame();
      }
      const published = editor.revision - revision, committing = performance.now();
      editor.commitBlockPaint();
      const commit = performance.now() - committing;
      steps.sort((a, b) => a - b);
      return {step: steps[steps.length >> 1], max: steps.at(-1), commit, published};
    });
    return {metrics: {'paint.step': result.step, 'paint.step-max': result.max, 'paint.commit': result.commit, 'paint.published': result.published}};
  },
  reset: context => context.request('undo'),
};

/**
 * Draw with the ground layer selected and its Place tool on stone (src/blocks/block-tools.mjs), the view fitted: what the scenarios
 * below start from. Answers the stage's point of a scene point.
 */
async function placeOnGround(context) {
  await context.evaluate(async () => {
    const {styk} = globalThis;
    if (!styk.drawing.active) await styk.studio.changeMode('draw');
    styk.editor.selectSheetLayer('layer-2');
    styk.state.selectedTrackId = 'layer-2';
    styk.timeline?.selectTrack?.('layer-2');
    styk.studio.sync();
    const tools = styk.drawing.blocks;
    tools.setTool('place');
    tools.current = tools.describe('perf:stone');
    tools.chip.update();
    styk.fit();
  });
  await context.settle();
  const {x, y} = await context.stage(), view = await context.evaluate(() => ({...globalThis.styk.state.view}));
  return point => ({x: x + view.x + point.x * view.scale, y: y + view.y + point.y * view.scale});
}
const leaveDraw = context => context.evaluate(async () => { await globalThis.styk.studio.changeMode('animate'); });

/** What the Place tool's stroke cost, as the tool measured its own calls (`lastGesture`). */
const PLACE_METRICS = {
  'place.step': {title: 'A paint step through the Place tool (median)', unit: 'ms', better: 'lower', digits: 2},
  'place.step-max': {title: 'The slowest paint step through the Place tool', unit: 'ms', better: 'lower', digits: 2},
  'place.commit': {title: 'The Place tool\'s commit, carried into the later keys', unit: 'ms', better: 'lower', digits: 1},
  'place.published': {title: 'Publications while the Place stroke was drawn', unit: '', better: 'lower', digits: 0},
  'place.steps': {title: 'Paint steps sent (one a frame at most)', unit: '', better: 'lower', digits: 0},
};

export const place = {
  id: 'blocks.place', area: 'blocks', title: 'Paint with the Place tool', kind: 'gesture',
  description: 'The Place tool in Draw (src/blocks/block-tools.mjs) on the ground layer: a mouse stroke of stone across the sky for 1.5 s, '
    + 'through the stage\'s pointer events, the points of a frame sent as one paint step, drawn from the session\'s draft, then committed '
    + 'as one entry carried into the later keys.',
  when: context => (context.workload.feature === 'blocks' ? null : 'the document has no block layer'),
  metrics: PLACE_METRICS,
  async setup(context) { return {at: await placeOnGround(context)}; },
  async run(context, state) {
    const from = state.at({x: 200, y: 420}), to = state.at({x: 1700, y: 360});
    await context.input.stroke(context.paths.line(from, to), {durationMs: 1500});
    await context.settle();
    const cost = await context.evaluate(() => globalThis.styk.drawing.blocks.lastGesture);
    return {metrics: {'place.step': cost?.step, 'place.step-max': cost?.stepMax, 'place.commit': cost?.commit, 'place.published': cost?.published, 'place.steps': cost?.steps}};
  },
  reset: context => context.request('undo'),
  teardown: leaveDraw,
};

/** The palette's own work: filtering, drawing, and the elements it inserted (it should insert none while used). */
const PALETTE_METRICS = {
  'palette.filter': {title: 'Filtering 1,300 blocks for a keystroke (slowest)', unit: 'ms', better: 'lower', digits: 2},
  'palette.draw': {title: 'Drawing the grid\'s visible rows (slowest)', unit: 'ms', better: 'lower', digits: 2},
  'palette.inserted': {title: 'Nodes inserted while typing, scrolling and changing category (the tooltip apart)', unit: '', better: 'lower', digits: 0},
};

/** 1,300 made-up blocks in ten categories, their pictures cells of one generated atlas, as the palette's set (in the page). */
async function madeUpBlocks() {
  const {styk} = globalThis;
  const count = 1300, columns = 64, sheet = new OffscreenCanvas(columns * 16, Math.ceil(count / columns) * 16), ctx = sheet.getContext('2d');
  const words = ['amber', 'basalt', 'cedar', 'dune', 'ember', 'fern', 'granite', 'heath', 'iris', 'jade', 'kelp', 'loam', 'moss'];
  const categories = ['Building', 'Natural', 'Wood', 'Stone', 'Ores', 'Plants', 'Coloured', 'Light', 'Redstone', 'Liquids'];
  const blocks = Array.from({length: count}, (_, i) => {
    const x = (i % columns) * 16, y = Math.floor(i / columns) * 16, hue = (i * 47) % 360;
    ctx.fillStyle = `hsl(${hue} 45% 45%)`; ctx.fillRect(x, y, 16, 16);
    ctx.fillStyle = `hsl(${hue} 45% 30%)`; ctx.fillRect(x + (i % 7), y + (i % 5) * 2, 6, 4);
    const name = `${words[i % words.length]} ${words[(i * 7) % words.length]} ${i}`;
    return {key: `made/${i}`, id: `made/${i}`, name, category: categories[i % categories.length], pack: null, mean: '#808080', atlas: {sheet, x, y, size: 16}};
  });
  const tools = styk.drawing.blocks;
  for (let tries = 0; !tools.palette && tries < 100; tries++) await new Promise(resolve => setTimeout(resolve, 20));
  tools.useBlocks(blocks);
}

export const palette = {
  id: 'blocks.palette', area: 'blocks', title: 'Search and scroll the block palette', kind: 'gesture',
  description: 'The block palette in Properties (src/blocks/block-palette.mjs) holding 1,300 made-up blocks drawn from one atlas: '
    + 'types a word and takes it back a key at a time, changes the category twice, and scrolls the grid with the wheel, counting the '
    + 'elements the page inserted meanwhile.',
  when: context => (context.workload.feature === 'blocks' ? null : 'the document has no block layer'),
  metrics: PALETTE_METRICS,
  async setup(context) {
    await placeOnGround(context);
    await context.evaluate(madeUpBlocks);
    await context.until(() => globalThis.styk.drawing.blocks.palette?.list?.length === 1300, {what: 'the palette holds the made-up blocks'});
    return {search: await context.rect('.blocks-palette-search input'), grid: await context.rect('.blocks-palette-grid')};
  },
  async run(context, state) {
    await context.evaluate(() => {
      const watch = globalThis.paletteWatch = {inserted: 0, filter: 0, draw: 0};
      // Elements and text nodes inserted anywhere but the app's one tooltip (which writes its label when it shows, wherever it shows).
      watch.observer = new MutationObserver(records => { for (const record of records) if (!record.target.closest?.('#ui-tooltip')) watch.inserted += record.addedNodes.length; });
      watch.observer.observe(document.body, {childList: true, subtree: true});
      const palette = globalThis.styk.drawing.blocks.palette, draw = palette.draw.bind(palette), refilter = palette.refilter.bind(palette);
      palette.draw = () => { draw(); watch.draw = Math.max(watch.draw, palette.timings.draw); };
      palette.refilter = () => { refilter(); watch.filter = Math.max(watch.filter, palette.timings.filter); };
      watch.restore = () => { delete palette.draw; delete palette.refilter; };
    });
    await context.input.click(state.search.centre.x, state.search.centre.y);
    for (const letter of 'granite') await context.input.key(letter);
    for (let i = 0; i < 7; i++) await context.input.key('Backspace');
    await context.evaluate(() => {
      const select = document.querySelector('.blocks-palette-category select');
      for (const value of ['Stone', 'all']) { select.value = value; select.dispatchEvent(new Event('change')); }
    });
    await context.input.wheel(state.grid.centre.x, state.grid.centre.y, {notches: 40, deltaY: 120, durationMs: 1200});
    await context.settle();
    const watch = await context.evaluate(() => { const w = globalThis.paletteWatch; w.observer.disconnect(); w.restore(); return {inserted: w.inserted, filter: w.filter, draw: w.draw}; });
    return {metrics: {'palette.filter': watch.filter, 'palette.draw': watch.draw, 'palette.inserted': watch.inserted}};
  },
  reset: context => context.evaluate(() => { const grid = document.querySelector('.blocks-palette-grid'); if (grid) grid.scrollTop = 0; }),
  teardown: leaveDraw,
};

export default [panFar, paint, place, palette];
