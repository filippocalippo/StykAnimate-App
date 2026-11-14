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

export default [panFar];
