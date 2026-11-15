/**
 * The block palette, Properties' Blocks section while a block layer and Place, Fill or Box are active (docs/BLOCKS.md
 * "In the interface"): a search field and a category (Recent, All and the catalogue's categories) on one row, then one
 * grid of every block.
 *
 * The grid is one focusable element (a listbox whose active option is one fixed element, `aria-activedescendant`,
 * named after the block it stands for) drawn on one canvas from the packs' atlases at a whole number of device pixels a
 * texel, never smoothed, only its visible rows. Typing, scrolling and changing category redraw the canvas and insert
 * nothing: an insertion makes the browser check the app's `:has()` rules again and costs 4 to 14 ms (docs/BLOCKS.md "In
 * the Library"). A fixed hover element follows the pointer over the tiles so the app's one tooltip names the block under
 * it, and carries a drag to a hotbar slot. Arrow keys, Home, End, Page Up and Page Down move; Enter or a click chooses;
 * Shift+F10 or a right-click opens the tile's menu (Put in slot).
 */
import {t as interfaceText} from '../localization.mjs';
import {localizedAttribute, localizedMarkup, localizedText, clearTranslation} from '../localization-bindings.mjs';
import {openMenu} from '../ui/ui-menu.mjs';
import {icon} from '../icons.mjs';
import {openConnectDialog} from './game-art-dialog.mjs';
import {blockName, categoryName} from './block-catalogue.mjs';
import {BLOCK_DRAG_TYPE, drawBlockPicture} from './block-hotbar.mjs';

const TILE = 36, TILE_TOUCH = 44, MIN_HEIGHT = 148, BOTTOM_GAP = 12;
let paletteCount = 0;
const touchLayout = () => globalThis.matchMedia?.('(pointer: coarse)')?.matches ?? false;

export class BlockPalette {
  constructor({tools}) {
    this.tools = tools;
    this.set = null; this.query = ''; this.category = 'all'; this.list = []; this.active = 0;
    this.width = 0; this.height = MIN_HEIGHT; this.columns = 1; this.tile = TILE; this.frame = 0; this.hovered = -1;
    this.timings = {filter: 0, draw: 0};
    const doc = globalThis.document, id = `blocks-palette-${++paletteCount}`;
    const root = this.root = doc.createElement('div');
    root.className = 'blocks-palette';
    localizedMarkup(root, `<div class="blocks-palette-tools">
        <label class="ui-field blocks-palette-search">${icon('search', 'ui-icon')}<input class="ui-field-input" type="search" autocomplete="off" spellcheck="false"></label>
        <label class="ui-field blocks-palette-category" data-select data-bare><select class="ui-field-input"></select>${icon('chevron-down', 'ui-icon ui-field-chev')}</label>
      </div>
      <div class="blocks-palette-grid" role="listbox" tabindex="0">
        <canvas class="blocks-palette-canvas" aria-hidden="true"></canvas>
        <div class="blocks-palette-spacer"></div>
        <div class="blocks-palette-hover" draggable="true" hidden></div>
        <div class="blocks-palette-option" role="option" id="${id}-active"></div>
      </div>
      <div class="blocks-palette-state" hidden><span></span></div>
      <p class="blocks-palette-note" hidden><span></span><button type="button" class="ui-button" data-variant="ghost" data-size="sm"><span class="ui-label"></span></button></p>`);
    this.search = root.querySelector('input');
    this.select = root.querySelector('select');
    this.grid = root.querySelector('.blocks-palette-grid');
    this.canvas = root.querySelector('canvas');
    this.spacer = root.querySelector('.blocks-palette-spacer');
    this.hover = root.querySelector('.blocks-palette-hover');
    this.option = root.querySelector('[role=option]');
    // The active option's words live in one text node that is rewritten, never replaced (a replaced node is an insertion).
    this.optionText = doc.createTextNode('');
    this.option.append(this.optionText);
    this.stateLine = root.querySelector('.blocks-palette-state');
    this.note = root.querySelector('.blocks-palette-note');
    localizedAttribute(this.search, 'placeholder', 'blocksWorld.searchBlocks');
    localizedAttribute(this.search, 'aria-label', 'blocksWorld.searchBlocks');
    localizedAttribute(this.select, 'aria-label', 'blocksWorld.category');
    localizedAttribute(this.root.querySelector('.blocks-palette-category'), 'data-tooltip', 'blocksWorld.category');
    localizedAttribute(this.grid, 'aria-label', 'blocksWorld.allBlocks');
    this.grid.setAttribute('aria-activedescendant', this.option.id);
    localizedText(this.note.querySelector('span'), 'blocksWorld.plainNote');
    localizedText(this.note.querySelector('.ui-label'), 'blocksWorld.connectGameArt');

    const events = this.events = new AbortController(), signal = events.signal;
    this.search.addEventListener('input', () => { this.query = this.search.value; this.refilter(); }, {signal});
    this.search.addEventListener('keydown', event => {
      if (event.key === 'ArrowDown' || event.key === 'Enter') { event.preventDefault(); this.grid.focus({preventScroll: true}); if (event.key === 'Enter') this.chooseActive(); }
      if (event.key === 'Escape' && this.search.value) { event.preventDefault(); event.stopPropagation(); this.search.value = ''; this.query = ''; this.refilter(); }
    }, {signal});
    this.select.addEventListener('change', () => { this.category = this.select.value; this.refilter(); }, {signal});
    this.grid.addEventListener('scroll', () => this.schedule(), {passive: true, signal});
    this.grid.addEventListener('keydown', event => this.key(event), {signal});
    this.grid.addEventListener('focus', () => this.schedule(), {signal});
    this.grid.addEventListener('blur', () => this.schedule(), {signal});
    this.grid.addEventListener('pointermove', event => this.pointer(event), {signal});
    this.grid.addEventListener('pointerleave', () => this.setHovered(-1), {signal});
    // A click chooses and leaves the keys with the grid (not the search field), so B, E, the digits… work at once.
    this.hover.addEventListener('click', () => { if (this.hovered >= 0) { this.active = this.hovered; this.grid.focus({preventScroll: true}); this.chooseActive(); } }, {signal});
    this.hover.addEventListener('contextmenu', event => { event.preventDefault(); if (this.hovered >= 0) this.menu(this.hovered, {x: event.clientX, y: event.clientY}); }, {signal});
    this.hover.addEventListener('dragstart', event => this.dragStart(event), {signal});
    this.note.querySelector('button').addEventListener('click', () => openConnectDialog({}), {signal});
    this.resize = new ResizeObserver(() => this.measure());
    this.resize.observe(this.grid);
    this.lastTheme = '';
  }

  /** Mounts the palette into its owned host (after an inspector render); measures again once it is in the page. */
  mount(host) {
    if (this.root.parentElement !== host) {
      host.replaceChildren(this.root);
      const panel = host.closest('#inspector');
      if (panel && panel !== this.panel) { this.resize.observe(panel); this.panel = panel; }
    }
    this.measure();
  }

  /** The blocks on offer changed (game art connected or removed). */
  setSet(set) {
    this.set = set;
    const options = [['recent', interfaceText('blocksWorld.recent'), 'blocksWorld.recent'], ['all', interfaceText('blocksWorld.all'), 'blocksWorld.all'],
      ...set.categories.map(category => [category, categoryName(category), null])];
    if (!options.some(([value]) => value === this.category)) this.category = 'all';
    this.select.replaceChildren(...options.map(([value, label, key]) => {
      const option = globalThis.document.createElement('option');
      option.value = value;
      if (key) localizedText(option, key); else { clearTranslation(option); option.textContent = label; }
      option.selected = value === this.category;
      return option;
    }));
    this.note.hidden = set.source !== 'plain';
    this.refilter();
  }

  refilter() {
    if (!this.set) return;
    const started = performance.now();
    const recent = this.tools.settingsValue('blocksRecent') ?? [];
    const activeId = this.list[this.active]?.id ?? this.tools.current?.id;
    this.list = this.set.find(this.query, this.category, recent);
    const found = this.list.findIndex(block => block.id === activeId);
    this.active = found >= 0 ? found : 0;
    this.timings.filter = performance.now() - started;
    const empty = !this.list.length;
    this.stateLine.hidden = !empty;
    // The state's words are written when they change, not at each keystroke.
    const stateKey = this.category === 'recent' && !this.query ? 'blocksWorld.noRecentBlocks' : 'blocks.noMatches';
    if (empty && this.stateKey !== stateKey) { localizedText(this.stateLine.firstElementChild, stateKey); this.stateKey = stateKey; }
    this.layout();
    this.grid.scrollTop = 0;
    if (this.active > 0) this.reveal(this.active);
    this.schedule();
    this.describe();
  }

  /** Width, height and columns, read when the panel's size changes (never while typing or scrolling). */
  measure() {
    if (!this.root.isConnected) return;
    this.tile = touchLayout() ? TILE_TOUCH : TILE;
    const width = this.grid.clientWidth;
    const scroller = this.panel ?? this.grid.parentElement;
    // The panel's own bottom padding stays clear, so the grid fills the panel and the panel never scrolls.
    const padding = scroller ? Number.parseFloat(getComputedStyle(scroller).paddingBottom) || 0 : 0;
    const room = scroller ? scroller.getBoundingClientRect().bottom - padding - this.grid.getBoundingClientRect().top - BOTTOM_GAP : MIN_HEIGHT;
    let height = Math.max(MIN_HEIGHT, Math.floor(room));
    if (height !== this.height) this.grid.style.blockSize = `${height}px`;
    // What sits under the grid (the plain blocks' note, the section's own spacing) comes off it too, so the panel fits.
    const over = scroller ? scroller.scrollHeight - scroller.clientHeight : 0;
    if (over > 0 && height > MIN_HEIGHT) { height = Math.max(MIN_HEIGHT, height - over); this.grid.style.blockSize = `${height}px`; }
    const changed = width !== this.width || height !== this.height;
    this.width = width; this.height = height;
    if (changed) this.layout();
    this.schedule();
  }

  layout() {
    this.columns = Math.max(1, Math.floor(this.width / this.tile));
    const rows = Math.ceil(this.list.length / this.columns);
    this.spacer.style.blockSize = `${Math.max(0, rows * this.tile)}px`;
    this.spacer.style.marginBlockStart = `${-this.height}px`;
  }

  schedule() { if (!this.frame) this.frame = requestAnimationFrame(() => { this.frame = 0; this.draw(); }); }

  /** Only the visible rows: one canvas the height of the grid, its tiles at whole device pixels. */
  draw() {
    if (!this.root.isConnected || !this.width) return;
    const started = performance.now();
    const dpr = globalThis.devicePixelRatio || 1, w = Math.round(this.width * dpr), h = Math.round(this.height * dpr);
    if (this.canvas.width !== w || this.canvas.height !== h) { this.canvas.width = w; this.canvas.height = h; this.canvas.style.blockSize = `${this.height}px`; }
    const ctx = this.canvas.getContext('2d'), colours = this.colours();
    ctx.clearRect(0, 0, w, h);
    const tile = this.tile, columns = this.columns, scroll = this.grid.scrollTop;
    const first = Math.floor(scroll / tile), last = Math.min(Math.ceil(this.list.length / columns), Math.ceil((scroll + this.height) / tile));
    const side = Math.max(16, Math.floor((tile - 4) * dpr / 16) * 16), pad = Math.floor((tile * dpr - side) / 2);
    const currentId = this.tools.current?.id, focused = globalThis.document.activeElement === this.grid;
    const {hover, accent, ring} = colours;
    const left = Math.floor((this.width - columns * tile) / 2);
    for (let row = first; row < last; row++) {
      for (let column = 0; column < columns; column++) {
        const index = row * columns + column, block = this.list[index];
        if (!block) break;
        const x = Math.round((left + column * tile) * dpr), y = Math.round((row * tile - scroll) * dpr), size = Math.round(tile * dpr);
        if (index === this.hovered) { ctx.fillStyle = hover; roundRect(ctx, x + 1, y + 1, size - 2, size - 2, 6 * dpr); ctx.fill(); }
        drawBlockPicture(ctx, block, x + pad, y + pad, side);
        if (block.id === currentId) { ctx.strokeStyle = accent; ctx.lineWidth = 2 * dpr; roundRect(ctx, x + dpr, y + dpr, size - 2 * dpr, size - 2 * dpr, 6 * dpr); ctx.stroke(); }
        if (focused && index === this.active) { ctx.strokeStyle = ring; ctx.lineWidth = 2 * dpr; ctx.setLineDash([3 * dpr, 2 * dpr]); roundRect(ctx, x + 3 * dpr, y + 3 * dpr, size - 6 * dpr, size - 6 * dpr, 5 * dpr); ctx.stroke(); ctx.setLineDash([]); }
      }
    }
    this.timings.draw = performance.now() - started;
  }

  /** The theme's colours for the tiles, read again only when the theme changes (a read per draw would restyle the page). */
  colours() {
    const html = globalThis.document.documentElement, dark = globalThis.matchMedia?.('(prefers-color-scheme: dark)')?.matches;
    const key = `${html.dataset.theme ?? ''}|${html.className}|${dark}`;
    if (this.colourKey !== key) {
      const style = getComputedStyle(this.root), read = (name, fallback) => style.getPropertyValue(name).trim() || fallback;
      const accent = read('--accent-line', '#0d99ff');
      this.colourCache = {hover: read('--surface-hover', 'rgba(0,0,0,.06)'), accent, ring: read('--focus-ring', accent)};
      this.colourKey = key;
    }
    return this.colourCache;
  }

  /** The active option's words: the block it stands for and its place, read by a screen reader. */
  describe() {
    const block = this.list[this.active];
    if (block) {
      const name = blockName(block);
      if (this.optionText.data !== name) this.optionText.data = name;
      this.option.setAttribute('aria-posinset', String(this.active + 1));
      this.option.setAttribute('aria-setsize', String(this.list.length));
      this.option.setAttribute('aria-selected', String(block.id === this.tools.current?.id));
    } else { this.optionText.data = ''; this.option.removeAttribute('aria-posinset'); }
  }

  indexAt(event) {
    const box = this.grid.getBoundingClientRect(), left = Math.floor((this.width - this.columns * this.tile) / 2);
    const x = event.clientX - box.left - left, y = event.clientY - box.top + this.grid.scrollTop;
    if (x < 0 || x >= this.columns * this.tile) return -1;
    const index = Math.floor(y / this.tile) * this.columns + Math.floor(x / this.tile);
    return index < this.list.length ? index : -1;
  }
  pointer(event) { this.setHovered(this.indexAt(event)); }
  /** Moves the hover element over the tile (its tooltip names the block); inserts nothing. */
  setHovered(index) {
    if (index === this.hovered) return;
    this.hovered = index;
    const block = this.list[index];
    this.hover.hidden = !block;
    if (block) {
      const left = Math.floor((this.width - this.columns * this.tile) / 2);
      const column = index % this.columns, row = Math.floor(index / this.columns);
      this.hover.style.inlineSize = this.hover.style.blockSize = `${this.tile}px`;
      this.hover.style.transform = `translate(${left + column * this.tile}px, ${row * this.tile}px)`;
      this.hover.dataset.tooltip = blockName(block);
    }
    this.schedule();
  }

  key(event) {
    const count = this.list.length;
    if (!count) return;
    const rows = Math.max(1, Math.floor(this.height / this.tile));
    const moves = {ArrowRight: 1, ArrowLeft: -1, ArrowDown: this.columns, ArrowUp: -this.columns, PageDown: rows * this.columns, PageUp: -rows * this.columns};
    let next = this.active;
    if (event.key in moves) next += moves[event.key];
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = count - 1;
    else if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); this.chooseActive(); return; }
    else if ((event.key === 'F10' && event.shiftKey) || event.key === 'ContextMenu') {
      event.preventDefault();
      const box = this.grid.getBoundingClientRect(), row = Math.floor(this.active / this.columns), column = this.active % this.columns;
      this.menu(this.active, {x: box.left + (column + 1) * this.tile, y: box.top + (row + 1) * this.tile - this.grid.scrollTop});
      return;
    } else return;
    event.preventDefault();
    event.stopPropagation();
    this.active = Math.max(0, Math.min(count - 1, next));
    this.reveal(this.active);
    this.describe();
    this.schedule();
  }
  reveal(index) {
    const top = Math.floor(index / this.columns) * this.tile, bottom = top + this.tile;
    if (top < this.grid.scrollTop) this.grid.scrollTop = top;
    else if (bottom > this.grid.scrollTop + this.height) this.grid.scrollTop = bottom - this.height;
  }
  chooseActive() {
    const block = this.list[this.active];
    if (block) this.tools.choose(block);
  }

  menu(index, point) {
    const block = this.list[index];
    if (!block) return;
    const slots = Array.from({length: 9}, (_, slot) => ({label: interfaceText('blocksWorld.slotN', {slot: slot + 1}), labelKey: 'blocksWorld.slotN', labelParams: {slot: slot + 1},
      run: () => this.tools.choose(block, {slot})}));
    openMenu({anchor: this.grid, point, invoker: this.grid, overlays: globalThis.window?.styk?.ui?.overlays ?? null, icon: name => icon(name), label: blockName(block),
      items: [{label: interfaceText('blocksWorld.paintWith'), labelKey: 'blocksWorld.paintWith', icon: 'block', run: () => this.tools.choose(block)},
        {label: interfaceText('blocksWorld.putInSlot'), labelKey: 'blocksWorld.putInSlot', submenu: slots}]});
  }

  dragStart(event) {
    const block = this.list[this.hovered];
    if (!block || !event.dataTransfer) { event.preventDefault(); return; }
    event.dataTransfer.setData(BLOCK_DRAG_TYPE, block.id);
    event.dataTransfer.effectAllowed = 'copy';
    const ghost = this.ghost ??= Object.assign(globalThis.document.createElement('canvas'), {width: 32, height: 32});
    const ctx = ghost.getContext('2d');
    ctx.clearRect(0, 0, 32, 32);
    drawBlockPicture(ctx, block, 0, 0, 32);
    try { event.dataTransfer.setDragImage(ghost, 16, 16); } catch { /* the default image */ }
  }

  /** The chip in the stage header asks for the search field. */
  focusSearch() { if (this.root.isConnected) this.search.focus(); }
  /** The current block changed: its tile's ring moves. */
  update() { this.describe(); this.schedule(); }
  destroy() { this.events.abort(); this.resize.disconnect(); cancelAnimationFrame(this.frame); this.root.remove(); }
}

function roundRect(ctx, x, y, w, h, r) {
  ctx.beginPath();
  if (ctx.roundRect) ctx.roundRect(x, y, w, h, r); else ctx.rect(x, y, w, h);
}
