/**
 * The stage header's options while a block tool paints (docs/BLOCKS.md "In the interface"): the current block (its
 * picture and its name) and the hotbar, nine slots on the number keys. Both are fixed elements made once and kept by
 * block-tools.mjs; choosing a block redraws their pictures and writes their names, and inserts nothing.
 *
 * A slot takes a block dragged onto it from the palette, or from its menu; clicking it, or its number key, makes its
 * block the current one. The slots are remembered between sessions by block id (the editor setting `blocksHotbar`).
 */
import {t as interfaceText} from '../localization.mjs';
import {clearTranslation, localizedAttribute, localizedText} from '../localization-bindings.mjs';
import {openMenu} from '../ui/ui-menu.mjs';
import {icon} from '../icons.mjs';
import {blockName} from './block-catalogue.mjs';

/** The drag type a palette tile carries: the block's id. */
export const BLOCK_DRAG_TYPE = 'application/x-styk-block';
const pictureCache = new Map();
const PICTURES_KEPT = 64;

/** A colour for a mean (`#rrggbb` from the catalogue, `[r, g, b, a]` from the document's palette). */
export function meanCSS(mean) {
  if (Array.isArray(mean)) return `rgba(${mean[0]},${mean[1]},${mean[2]},${(mean[3] ?? 255) / 255})`;
  return typeof mean === 'string' ? mean : 'transparent';
}

/** The picture of a document's palette entry that is not on offer, decoded once (`onLoad` when it arrives). */
function documentPicture(entry, onLoad) {
  if (!entry?.data_url || typeof Image === 'undefined') return null;
  let image = pictureCache.get(entry.id);
  if (image?.src !== entry.data_url) {
    image = new Image();
    image.addEventListener('load', onLoad, {once: true});
    image.src = entry.data_url;
    pictureCache.set(entry.id, image);
    while (pictureCache.size > PICTURES_KEPT) pictureCache.delete(pictureCache.keys().next().value);
  }
  return image.complete && image.naturalWidth ? image : null;
}

/**
 * Draws `block` (a block on offer, or `{entry}` of the document's palette) into the square `x, y, side` of `ctx`, in
 * device pixels, at a whole number of pixels a texel and never smoothed; its mean colour while it has no picture.
 */
export function drawBlockPicture(ctx, block, x, y, side, {entry = null, onLoad = null} = {}) {
  ctx.imageSmoothingEnabled = false;
  const atlas = block?.atlas;
  if (atlas?.sheet) {
    const texel = Math.max(1, Math.floor(side / atlas.size)), shown = texel * atlas.size, at = Math.floor((side - shown) / 2);
    ctx.drawImage(atlas.sheet, atlas.x, atlas.y, atlas.size, atlas.size, x + at, y + at, shown, shown);
    return;
  }
  const image = entry ? documentPicture(entry, onLoad) : null;
  if (image) {
    const size = image.naturalWidth, texel = Math.max(1, Math.floor(side / size)), shown = texel * size, at = Math.floor((side - shown) / 2);
    ctx.drawImage(image, 0, 0, size, size, x + at, y + at, shown, shown);
    return;
  }
  const mean = block?.mean ?? entry?.mean;
  if (mean) { ctx.fillStyle = meanCSS(mean); ctx.fillRect(x + 2, y + 2, side - 4, side - 4); }
}

/** A small canvas sized for `css` pixels at the screen's density, cleared. */
function prepare(canvas, css) {
  const dpr = globalThis.devicePixelRatio || 1, side = Math.round(css * dpr);
  if (canvas.width !== side) { canvas.width = side; canvas.height = side; }
  const ctx = canvas.getContext('2d');
  ctx.clearRect(0, 0, side, side);
  return {ctx, side};
}

/** What a slot or the chip shows for a block id: the block on offer, else the document's palette entry. */
function shownFor(tools, id) {
  if (!id) return null;
  const block = tools.set?.byId.get(id) ?? null;
  const entry = block ? null : tools.editor.report._styk?.blockPalette?.find(item => item.id === id) ?? null;
  return block || entry ? {block, entry, name: block ? blockName(block) : entry.name} : null;
}

/** The current block: its picture and its name; a click goes to the palette's search. */
export class CurrentBlock {
  constructor({tools}) {
    this.tools = tools;
    const doc = globalThis.document;
    this.element = doc?.createElement('button') ?? {nodeType: 1};
    if (!doc) return;
    const button = this.element;
    button.type = 'button';
    button.className = 'ui-button blocks-current';
    button.dataset.size = 'sm';
    this.canvas = doc.createElement('canvas');
    this.canvas.className = 'blocks-current-picture';
    this.canvas.setAttribute('aria-hidden', 'true');
    this.name = doc.createElement('span');
    this.name.className = 'ui-label blocks-current-name';
    button.append(this.canvas, this.name);
    button.addEventListener('click', () => tools.palette?.focusSearch());
    this.update();
  }
  update() {
    if (!this.canvas) return;
    const current = this.tools.current, shown = current ? shownFor(this.tools, current.id) : null;
    const {ctx, side} = prepare(this.canvas, 18);
    if (shown) drawBlockPicture(ctx, shown.block, 0, 0, side, {entry: shown.entry, onLoad: () => this.update()});
    const name = shown?.name ?? current?.name ?? '';
    if (name) {
      // A block's name is data: one text node, rewritten in place.
      clearTranslation(this.name);
      if (this.name.firstChild?.nodeType === 3 && !this.name.firstChild.nextSibling) { if (this.name.firstChild.data !== name) this.name.firstChild.data = name; }
      else this.name.textContent = name;
    }
    else localizedText(this.name, 'blocksWorld.chooseABlockShort');
    localizedAttribute(this.element, 'data-tooltip', name ? 'blocksWorld.currentBlockTip' : 'blocksWorld.chooseABlockTip', {name});
  }
}

/** The nine slots, one group: Tab reaches it once and the arrow keys move along it (the bar's roving focus). */
export class BlockHotbar {
  constructor({tools, slots}) {
    this.tools = tools;
    this.ids = Array(slots).fill(null);
    const doc = globalThis.document;
    this.element = doc?.createElement('div') ?? {nodeType: 1};
    if (!doc) return;
    const bar = this.element;
    bar.className = 'blocks-hotbar';
    bar.setAttribute('role', 'radiogroup');
    localizedAttribute(bar, 'aria-label', 'blocksWorld.hotbar');
    this.slots = this.ids.map((_, index) => {
      const button = doc.createElement('button');
      button.type = 'button';
      button.className = 'blocks-slot';
      button.setAttribute('role', 'radio');
      button.dataset.slot = String(index);
      const canvas = doc.createElement('canvas');
      canvas.setAttribute('aria-hidden', 'true');
      button.append(canvas);
      button.addEventListener('click', () => tools.chooseSlot(index));
      button.addEventListener('contextmenu', event => { event.preventDefault(); this.menu(index, button); });
      button.addEventListener('dragover', event => {
        if (!event.dataTransfer?.types?.includes(BLOCK_DRAG_TYPE)) return;
        event.preventDefault(); event.dataTransfer.dropEffect = 'copy'; button.dataset.dropTarget = '';
      });
      button.addEventListener('dragleave', () => { delete button.dataset.dropTarget; });
      button.addEventListener('drop', event => {
        delete button.dataset.dropTarget;
        const id = event.dataTransfer?.getData(BLOCK_DRAG_TYPE);
        if (!id) return;
        event.preventDefault();
        const block = tools.set?.byId.get(id);
        if (block) tools.choose(block, {slot: index});
      });
      bar.append(button);
      return {button, canvas};
    });
    this.update();
  }
  /** The stored slots (ids), else the first blocks of a plain set; game art starts empty and fills as blocks are chosen. */
  load(stored, set) {
    const ids = Array.isArray(stored) ? stored.slice(0, this.ids.length).map(id => (typeof id === 'string' ? id : null)) : null;
    if (ids?.some(Boolean)) ids.forEach((id, i) => { this.ids[i] = id; });
    else if (set?.source === 'plain') ['grass', 'dirt', 'stone', 'planks', 'log', 'leaves', 'brick', 'glass', 'water']
      .forEach((id, i) => { this.ids[i] = `plain/${id}`; });
    this.update();
  }
  set(index, id) {
    if (index < 0 || index >= this.ids.length) return;
    const other = this.ids.indexOf(id);
    if (other >= 0 && other !== index) this.ids[other] = this.ids[index];
    this.ids[index] = id;
    this.update();
  }
  update() {
    if (!this.slots) return;
    const tools = this.tools;
    this.slots.forEach(({button, canvas}, index) => {
      const id = this.ids[index], shown = shownFor(tools, id);
      const {ctx, side} = prepare(canvas, 20);
      if (shown) drawBlockPicture(ctx, shown.block, 0, 0, side, {entry: shown.entry, onLoad: () => this.update()});
      const checked = String(index === tools.slot);
      if (button.getAttribute('aria-checked') !== checked) button.setAttribute('aria-checked', checked);
      button.dataset.empty = shown ? 'false' : 'true';
      localizedAttribute(button, 'aria-label', shown ? 'blocksWorld.slotLabel' : 'blocksWorld.emptySlotLabel', {slot: index + 1, name: shown?.name ?? ''});
      localizedAttribute(button, 'data-tooltip', shown ? 'blocksWorld.slotLabel' : 'blocksWorld.emptySlotLabel', {slot: index + 1, name: shown?.name ?? ''});
      button.setAttribute('aria-keyshortcuts', String(index + 1));
    });
  }
  menu(index, anchor) {
    const tools = this.tools;
    openMenu({anchor, overlays: globalThis.window?.styk?.ui?.overlays ?? null, icon: name => icon(name), label: interfaceText('blocksWorld.hotbar'), labelKey: 'blocksWorld.hotbar',
      items: [{label: interfaceText('blocksWorld.clearSlot'), labelKey: 'blocksWorld.clearSlot', icon: 'close', disabled: !this.ids[index],
        run: () => { this.ids[index] = null; tools.saveHotbar(); this.update(); }}]});
  }
}
