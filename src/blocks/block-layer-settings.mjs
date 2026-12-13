/**
 * What Properties shows while a block layer is selected in Draw (docs/BLOCKS.md "In the interface"):
 *
 *   - with a tool that puts a block down (Place, Fill, Box), one **Blocks** section: the palette (block-palette.mjs),
 *     which keeps its own element in an owned host, so a render never rebuilds it;
 *   - with the other tools, the layer's own settings: **Block layer** (the cell size, Darken, Tint; its title action
 *     clears the shade), the layer's **Parallax** (the existing control, camera-motion-ui.mjs), and **Pictures**: where
 *     the project's blocks came from, with *Use current pack*, which gives every block the picture the connected game
 *     art has for its id, in one history step.
 *
 * The fields edit through PropertyControls as Draw's settings do (`draw:` keys): a scrub previews here and lands as one
 * `setBlockLayer` call when it ends.
 */
import {t as interfaceText} from '../localization.mjs';
import {parallaxView} from '../camera-motion-ui.mjs';
import {blockEditGuard} from './app-context.mjs';
import {blockReaders} from './block-catalogue.mjs';
import {CRACKS_ID, cracksRecord, gameCracks} from './block-effects.mjs';

const FIELDS = Object.freeze({blockCell: 'cell', blockDarken: 'darken'});
const TOOL_NAMES = Object.freeze({place: 'blocksWorld.place', break: 'blocksWorld.break', fill: 'blocksWorld.fill', box: 'blocksWorld.box',
  select: 'blocksWorld.select', pick: 'blocksWorld.pick', pan: 'studioShell.panCanvas'});
const TOOL_GLYPHS = Object.freeze({place: 'block', break: 'block-break', fill: 'paint-bucket', box: 'block-box', select: 'select-cells', pick: 'eyedropper', pan: 'hand'});
export const toolNameKey = tool => TOOL_NAMES[tool] ?? 'blocksWorld.blocks';
export const toolGlyph = tool => TOOL_GLYPHS[tool] ?? 'block';

/** The descriptor (inspector-kit.mjs) for the block layer in Draw. */
export function blockInspector(tools, {number}) {
  const layer = tools.layer, tool = tools.tool, nameKey = toolNameKey(tool);
  const target = {name: interfaceText(nameKey), nameKey, glyph: toolGlyph(tool)};
  if (tools.painting) {
    return {kind: 'drawing', target, sections: [
      {id: 'blocks', title: interfaceText('blocksWorld.blocks'), titleKey: 'blocksWorld.blocks', rows: [
        {kind: 'owned', key: 'blocks-palette', className: 'blocks-palette-host', section: 'blocks-palette', controls: 4},
      ]},
    ]};
  }
  const blocks = layer.blocks, shade = blocks.shade ?? {darken: 0, tint: null};
  const pending = tools.pendingSettings?.layer === layer.id ? tools.pendingSettings : {};
  const tint = shade.tint;
  const summary = pictureSummary(tools);
  const tile = tools.selectedTile;
  return {kind: 'drawing', target, sections: [
    ...(tool === 'select' ? [{id: 'block-selection', title: interfaceText('blocksWorld.paintedTile'), titleKey: 'blocksWorld.paintedTile',
      open: true, place: 'titled', rows: [
        ...(tile ? [{kind: 'meta', text: interfaceText('blocksWorld.tileAt', tile), textKey: 'blocksWorld.tileAt', textParams: {name: tile.name, x: tile.x, y: tile.y}},
          {kind: 'actions', fill: true, items: [{text: true, icon: 'block', label: interfaceText('blocksWorld.convertEntity'), labelKey: 'blocksWorld.convertEntity',
            data: {'draw-action': 'blocks-convert'}, disabled: layer.locked || layer.visible === false}]}] : []),
        {kind: 'meta', text: interfaceText(tile ? 'blocksWorld.convertTip' : 'blocksWorld.selectTip'), textKey: tile ? 'blocksWorld.convertTip' : 'blocksWorld.selectTip'},
      ]}] : []),
    {id: 'block-layer', title: interfaceText('blocksWorld.blockLayer'), titleKey: 'blocksWorld.blockLayer',
      actions: [{icon: 'reset', label: interfaceText('blocksWorld.resetShade'), labelKey: 'blocksWorld.resetShade', data: {'draw-action': 'blocks-reset-shade'},
        disabled: !shade.darken && !tint || layer.locked}],
      rows: [{kind: 'grid', rows: [
        number(interfaceText('blocksWorld.cellSize'), 'draw:blockCell', pending.cell ?? blocks.cell, 'px',
          {min: 4, max: 128, precision: 0, labelKey: 'blocksWorld.cellSize', disabled: layer.locked, tip: interfaceText('blocksWorld.cellSizeTip'), tipKey: 'blocksWorld.cellSizeTip'}),
        number(interfaceText('blocksWorld.darken'), 'draw:blockDarken', (pending.darken ?? shade.darken) * 100, '%',
          {min: 0, max: 100, precision: 0, labelKey: 'blocksWorld.darken', disabled: layer.locked}),
        {kind: 'color', id: 'block-layer-tint', picker: 'paint', label: interfaceText('blocksWorld.tint'), labelKey: 'blocksWorld.tint',
          description: interfaceText('blocksWorld.tint'), descriptionKey: 'blocksWorld.tint', value: tint ?? '#ffffff',
          caption: tint ? tint.slice(1).toUpperCase() : interfaceText('blocksWorld.noTint'), data: {'draw-setting': 'blockTint'}, disabled: layer.locked},
      ]}]},
    {id: 'parallax', bare: true, rows: [{kind: 'markup', html: parallaxView(tools.editor, layer.id)}]},
    {id: 'block-pictures', title: interfaceText('blocksWorld.pictures'), titleKey: 'blocksWorld.pictures',
      actions: [{text: true, label: interfaceText('blocksWorld.useCurrentPack'), labelKey: 'blocksWorld.useCurrentPack', variant: 'ghost',
        tip: interfaceText('blocksWorld.useCurrentPackTip'), tipKey: 'blocksWorld.useCurrentPackTip', data: {'draw-action': 'blocks-use-current-pack'},
        disabled: tools.set?.source !== 'game' || !summary.count || tools.repacking}],
      rows: [{kind: 'meta', text: summary.text, textKey: summary.key, textParams: summary.params}]},
  ]};
}

/** "18 blocks · 1.21.5", "18 blocks · made by the app", "18 blocks · 3 without a picture". */
export function pictureSummary(tools) {
  // The cracks a Break draws are a picture of the palette, not a block (block-effects.mjs).
  const palette = (tools.editor.report._styk?.blockPalette ?? []).filter(entry => entry.id !== CRACKS_ID);
  const packs = new Map((tools.set?.packs ?? []).map(pack => [pack.id, pack.version ?? pack.label]));
  let plain = 0, standIn = 0;
  const from = new Map();
  for (const entry of palette) {
    const source = entry.source ?? {};
    if (source.kind === 'plain') plain++;
    else if (source.standIn || !source.pack) standIn++;
    else { const name = packs.get(source.pack) ?? interfaceText('blocksWorld.anotherPack'); from.set(name, (from.get(name) ?? 0) + 1); }
  }
  const count = palette.length;
  if (!count) return {count, key: 'blocksWorld.noBlocksYet', params: {}, text: interfaceText('blocksWorld.noBlocksYet')};
  const origin = from.size ? [...from.entries()].sort((a, b) => b[1] - a[1])[0][0] : plain ? {messageKey: 'blocksWorld.madeByTheApp'} : '';
  const params = {blocks: {messageKey: 'blocksWorld.blockCount', messageParams: {count}}, origin, missing: standIn};
  const key = standIn ? 'blocksWorld.blocksFromMissing' : 'blocksWorld.blocksFrom';
  return {count, key, params, text: interfaceText(key, params)};
}

/** A Properties field's value (`draw:blockCell`, `draw:blockDarken`, in the field's unit). */
export function blockLayerValue(tools, key) {
  const name = FIELDS[key.replace(/^draw:/, '')], layer = tools.layer;
  if (!name || !layer) return 0;
  const pending = tools.pendingSettings?.layer === layer.id ? tools.pendingSettings[name] : undefined;
  if (name === 'cell') return pending ?? layer.blocks.cell;
  return (pending ?? layer.blocks.shade?.darken ?? 0) * 100;
}

/** A field's edit: previewed until `commit`, then one `setBlockLayer` call. */
export function blockLayerChange(tools, key, value, {commit = false} = {}) {
  const name = FIELDS[key.replace(/^draw:/, '')], layer = tools.layer;
  if (!name || !layer) return false;
  const v = name === 'cell' ? Math.round(Math.max(4, Math.min(128, value))) : Math.max(0, Math.min(1, value / 100));
  if (!commit) { tools.pendingSettings = {...(tools.pendingSettings?.layer === layer.id ? tools.pendingSettings : {}), layer: layer.id, [name]: v}; return true; }
  tools.pendingSettings = null;
  const current = name === 'cell' ? layer.blocks.cell : layer.blocks.shade?.darken ?? 0;
  if (v === current) { tools.onUI(); return true; }
  try { tools.editor.setBlockLayer(layer.id, {[name]: v}); } catch (error) { tools.onError(error); }
  tools.onUI(); tools.onRender();
  return true;
}

/** The colour picker of the Tint field: it lands when the picker closes, as one step. */
export function tintPicker(tools, input) {
  const layer = tools.layer;
  if (!layer) return false;
  const value = layer.blocks.shade?.tint ?? '#ffffff';
  return {anchor: input, title: interfaceText('blocksWorld.tint'), titleKey: 'blocksWorld.tint', titleParams: {}, gradients: false, alpha: false, placement: 'side',
    paint: {type: 'solid', stops: [{offset: 0, color: value.slice(1).match(/../g).map(n => parseInt(n, 16)), opacity: 1}]},
    onChange: paint => {
      const hex = '#' + paint.stops[0].color.slice(0, 3).map(n => Math.round(n).toString(16).padStart(2, '0')).join('');
      if (hex === layer.blocks.shade?.tint) return;
      tools.editor.setBlockLayer(layer.id, {tint: hex});
      tools.onUI(); tools.onRender();
    }};
}

/** The section actions: clear the shade; give every block the connected game art's picture for its id. */
export async function blockLayerAction(tools, name) {
  const layer = tools.layer;
  if (!layer) return false;
  if (name === 'blocks-convert') return tools.convertTile();
  if (name === 'blocks-reset-shade') { tools.editor.setBlockLayer(layer.id, {darken: 0, tint: null}); tools.onUI(); tools.onRender(); return true; }
  if (name !== 'blocks-use-current-pack') return false;
  const set = tools.set, service = set?.service;
  if (!service || tools.repacking) return true;
  const current = blockEditGuard(tools.editor, {unchanged: true});
  tools.repacking = true; tools.onUI();
  try {
    const {browserPictureDecoder, paletteBlock} = await blockReaders();
    if (!current()) return false;
    const palette = tools.editor.report._styk?.blockPalette ?? [], decode = browserPictureDecoder({maxPixels: 4096 * 4096}), records = [];
    for (const entry of palette) {
      const [key, variant = ''] = entry.id.split('@');
      const block = set.byId.get(key);
      if (!block?.entry) continue;
      const top = variant === 'end' && Boolean(block.entry.top);
      let picture = null;
      try { picture = await decode(await service.picture(block.entry, {top})); } catch { picture = null; }
      if (!picture) continue;
      const made = paletteBlock({id: entry.id, key, name: entry.name, variant, entry: block.entry, color: [128, 128, 128]}, picture);
      records.push({id: made.id, data_url: made.data_url, frames: made.frames, frametime: made.frametime, ...(made.order ? {order: made.order} : {}), ...(made.tint ? {tint: made.tint} : {}), mean: made.mean, source: made.source});
    }
    // The cracks a Break draws take the pack's own crack pictures too.
    if (palette.some(entry => entry.id === CRACKS_ID)) {
      const found = await gameCracks(service).catch(() => null);
      if (found) { const {id, data_url, frames, frametime, mean, source} = cracksRecord(found.picture, found.source); records.push({id, data_url, frames, frametime, mean, source}); }
    }
    if (!current() || tools.set !== set) return false;
    if (records.length) tools.editor.replaceBlockPictures(records);
    const blocks = records.filter(record => record.id !== CRACKS_ID).length;
    tools.say(blocks ? 'blocksWorld.repacked' : 'blocksWorld.nothingToRepack', {count: blocks});
  } catch (error) { tools.onError(error); } finally { tools.repacking = false; tools.onUI(); tools.onRender(); }
  return true;
}
