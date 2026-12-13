/**
 * Making a block layer (docs/BLOCKS.md "In the interface"), the one helper behind every place a drawing layer is made
 * today: Draw's + corner list, the timeline's New layer split and its menu, and the Layers popover. The new layer is
 * named "Blocks 1", "Blocks 2"…, selected, and ready to paint: Draw opens with the block tools when it was not open.
 */
import {t as interfaceText} from '../localization.mjs';
import {blockEditGuard} from './app-context.mjs';

const usable = layer => Boolean(layer?.blocks) && layer.visible !== false && !layer.locked;

/** The next free "Blocks n" name. */
export function nextBlockLayerName(editor) {
  const names = new Set((editor.layers ?? []).map(layer => layer.name));
  for (let n = 1; ; n++) {
    const name = interfaceText('blocksWorld.layerName', {n});
    if (!names.has(name)) return name;
  }
}

/**
 * The engine's `createBlockLayer` (call it inside a history batch), its first key then held for the whole animation: a world is
 * painted once and shows on every frame (a drawing layer's first cel holds one frame). The timeline's own `sheetInsertFrames` on
 * that layer alone, so no other layer moves.
 */
export function makeWorldLayer(editor, name, options = {}) {
  const layer = editor.createBlockLayer(name, options), total = Math.floor(editor.totalTicks ?? 1);
  if (total > 1) editor.sheetInsertFrames([layer.id], 1, total - 1);
  return layer;
}

/**
 * Makes a block layer and selects it, as one history step. The block tools' current block joins the palette in the same step
 * when the palette lacks it, so the first stroke on the new layer is drawn as it goes and is one step of its own. `tools` are
 * the block tools (src/blocks/block-tools.mjs), the app's by default.
 */
export function createBlockLayer(editor, {tools = globalThis.window?.styk?.drawing?.blocks} = {}) {
  const name = nextBlockLayerName(editor), record = tools?.readyRecord?.() ?? null;
  let layer = null;
  editor.movieclipBatch(interfaceText('blocksWorld.newBlockLayer'), () => {
    layer = makeWorldLayer(editor, name);
    if (record) editor.addBlockDefinitions([record]);
  });
  selectBlockLayer(editor, layer.id);
  return layer;
}

/** Selects layer `id` for the editor, the app and the timeline (the app puts the timeline back on its own selected track). */
export function selectBlockLayer(editor, id, app = globalThis.window?.styk) {
  editor.selectSheetLayer(id);
  if (app?.state) app.state.selectedTrackId = id;
  app?.timeline?.selectTrack?.(id);
}

/** Opens Draw on the block layer (a no-op when it is open). `app` is the app's `window.styk`. */
export async function openDraw(app) {
  if (app?.drawing?.active) return;
  await app?.studio?.changeMode?.('draw');
}

/** New block layer, wherever it is offered: made, selected, and Draw opened on it. */
export async function newBlockLayer({editor, app = globalThis.window?.styk} = {}) {
  // The blocks on offer first, so the current block joins the palette in the step that makes the layer.
  const current = blockEditGuard(editor);
  await app?.drawing?.blocks?.ensureSet?.().catch(() => {});
  if (!current()) return null;
  const layer = createBlockLayer(editor, {tools: app?.drawing?.blocks});
  await openDraw(app);
  return layer;
}

/** A block layer to paint on: the selected one, else the block layer above the others, else a new one; Draw opened on it. */
export async function openBlockLayer({editor, app = globalThis.window?.styk}) {
  const active = editor.getLayer?.(editor.activeLayerId);
  let layer = usable(active) ? active : [...(editor.layers ?? [])].reverse().find(usable) ?? null;
  if (layer && layer !== active) selectBlockLayer(editor, layer.id, app);
  if (!layer) layer = createBlockLayer(editor, {tools: app?.drawing?.blocks});
  await openDraw(app);
  return layer;
}
