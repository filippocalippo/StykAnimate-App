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
      editor.beginBlockPaint({layer: 'layer-ground', tool: 'place', block: 3});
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

export default [panFar, paint];
