/**
 * Painting a block layer in Draw (docs/BLOCKS.md "In the interface", docs/DRAWING.md "A block layer"): while the
 * selected layer is a block layer, Draw's rail shows these tools instead of the painting tools, the stage header shows
 * the current block and the hotbar, and Properties shows the palette (block-palette.mjs) or the layer's settings.
 *
 *   Place  B   drag to place the current block; right-drag breaks; Shift continues in a straight line; Alt picks
 *   Break  E   drag to break
 *   (Animated Place writes a clip and its key. Select lifts one tile into Animate with its own breakage keys.)
 *   Fill   G   click: the joined cells of one block (Replace same) or the joined empty cells (Fill air)
 *   Box    U   drag a rectangle of the current block; right-drag a rectangle of air
 *   Select L   drag a rectangle; drag inside it to move it (Copy, or Alt, leaves the blocks where they were)
 *   Pick   I   click: the block under the pointer becomes the current block
 *   Pan    H   (and Space held, the middle button, two fingers)
 *
 * Every gesture is one history step and is drawn from the engine's draft while it lasts (docs/engine/blocks.md,
 * "The gestures"): a pointer's points are gathered and sent once a frame, nothing is published until the gesture ends.
 * Points are in the layer's own scene units: the editing stage shows no parallax (it is not seen through the camera).
 *
 * The drawing controller (src/drawing-controller.mjs) owns Draw and asks this controller wherever the layer kind
 * decides: its pointer events, its overlay, its tool, its inspector and its options. Nothing here holds the document:
 * every edit is an editor call.
 */
import {t as interfaceText} from '../localization.mjs';
import {messageError} from '../localized-error.mjs';
import {UserActionError} from '../user-action-error.mjs';
import {worldToScreen} from '../renderer-geometry.mjs';
import {registerCardKind} from './card-kinds.mjs';
import {blockEditGuard, gameArt} from './app-context.mjs';
import {blockName, blockRecord, loadBlocks, makeSet, plainRecord} from './block-catalogue.mjs';
import {BlockHotbar, CurrentBlock} from './block-hotbar.mjs';
import {BlockPalette} from './block-palette.mjs';
import {newBlockLayer, openBlockLayer} from './block-layers.mjs';
import {bringInBuild} from './build-dialog.mjs';
import {blockInspector, blockLayerAction, blockLayerChange, blockLayerValue, tintPicker, toolNameKey} from './block-layer-settings.mjs';
import {BlockEffects} from './block-effects.mjs';

/** The tools, by the rail's `data-tool` (`blocks-<tool>`); Pan is the rail's shared `hand`. */
export const BLOCK_TOOLS = Object.freeze(['place', 'break', 'fill', 'box', 'select', 'pick']);
/** The tools Properties shows the palette for: the ones that put a block down. */
const PAINTING = new Set(['place', 'fill', 'box']);
const HOTBAR_SLOTS = 9;
const RECENT = 24;
/** The engine's refusals a person meets while editing blocks, as the app's user-action errors (warnings). */
const REFUSALS = /^errors\.(?:blocks|editorLayerSheet)\./;
export const asUserAction = error => (error && !(error instanceof UserActionError) && REFUSALS.test(error.messageKey ?? '')
  ? messageError(new UserActionError(error.message), error.messageKey, error.messageParams ?? {}) : error);
const toolOf = id => (typeof id === 'string' && id.startsWith('blocks-') ? id.slice(7) : null);
const isBlockLayer = layer => Boolean(layer?.blocks && layer.kind === 'layer');
const sameRect = (a, b) => a?.x0 === b?.x0 && a?.y0 === b?.y0 && a?.x1 === b?.x1 && a?.y1 === b?.y1;
const ordered = ({x0, y0, x1, y1}) => ({x0: Math.min(x0, x1), y0: Math.min(y0, y1), x1: Math.max(x0, x1), y1: Math.max(y0, y1)});

export class BlockTools {
  constructor({drawing, editor, state, overlay, viewport, onRender, onOverlayRender, onUI, onError, onStatus, beforeEdit}) {
    // The engine's refusal of a block edit (a fill too large, a hidden layer, a cell past the world's edge) is the person's
    // precondition, said as a warning, never an app failure to send feedback about or count as a problem.
    Object.assign(this, {drawing, editor, state, overlay, viewport, onRender, onOverlayRender, onUI, onError: error => onError(asUserAction(error)), onStatus, beforeEdit});
    this.lastTool = 'place';
    this.drawTool = 'drawing-brush';
    this.fillMode = 'same';
    this.copy = false;
    this.selection = null;      // {layer, x0, y0, x1, y1} in cells, corners included
    this.gesture = null;
    this.hover = null;          // the cell under the pointer, {x, y}
    this.lastPoint = null;      // where the last stroke ended, for Shift: {layer, point}
    this.current = null;        // the block that is placed: {id, name, block?}
    this.slot = 0;
    this.set = null;            // the blocks on offer (block-catalogue.mjs)
    this.records = new Map();   // id → promise of the block's palette entry, while it is being made
    this.paletteIndex = {palette: null, ids: new Map()};
    this.cancelledAt = -Infinity;
    this.chip = new CurrentBlock({tools: this});
    this.hotbar = new BlockHotbar({tools: this, slots: HOTBAR_SLOTS});
    this.palette = null;        // made with the inspector (block-palette.mjs), kept after
    this.effects = new BlockEffects(this);   // Animated Place and embedded crack strips (block-effects.mjs)
    const events = this.events = new AbortController(), signal = events.signal;
    editor.addEventListener('change', event => {
      const kind = event.detail?.kind;
      if (kind === 'document') { this.dropGesture(); this.selection = null; this.paletteIndex = {palette: null, ids: new Map()}; }
      if (kind === 'history') this.dropGesture();
      if (kind === 'seek' && this.gesture) this.finish();
      if (this.selection && this.selection.layer !== editor.activeLayerId) this.selection = null;
    }, {signal});
    overlay.addEventListener('pointerleave', () => { if (this.hover) { this.hover = null; this.onOverlayRender(); } }, {signal});
    // The Library's block cards and the palette choose the same block (docs/BLOCKS.md "In the Library").
    this.unregister = registerCardKind('block', {
      activate: entry => this.chooseFromLibrary(entry),
      menu: entry => [{label: interfaceText('blocksWorld.paintWith'), labelKey: 'blocksWorld.paintWith', icon: 'block', run: () => this.chooseFromLibrary(entry)}],
    });
    // The blocks on offer are read when a block layer is first used (the game-art service loads only when it is needed).
  }

  // ---------------------------------------------------------------------------
  // What is shown

  /** The active layer while Draw is open and it is a block layer, else null. */
  get layer() {
    if (!this.drawing.active) return null;
    const layer = this.editor.getLayer?.(this.editor.activeLayerId);
    return isBlockLayer(layer) ? layer : null;
  }
  get active() { return Boolean(this.layer); }
  /** The block tool in use ('pan' for the rail's Pan). */
  get tool() { return this.state.tool === 'hand' ? 'pan' : toolOf(this.state.tool) ?? this.lastTool; }
  get painting() { return PAINTING.has(this.tool); }

  /**
   * Keeps the rail's tool in step with the layer kind: a block layer selected in Draw gets the block tool last used,
   * a drawing layer the painting tool it had. Answers the rail's set: 'blocks' or 'draw'.
   */
  railMode() {
    if (this.active) this.ensureSet();
    const active = this.active, tool = this.state.tool;
    if (active && !toolOf(tool) && tool !== 'hand') { this.drawTool = tool; this.state.tool = `blocks-${this.lastTool}`; this.sync(); }
    if (!active && toolOf(tool)) { this.finish(); this.state.tool = this.drawTool ?? 'drawing-brush'; }
    return active ? 'blocks' : 'draw';
  }

  setTool(name) {
    if (name !== 'pan' && !BLOCK_TOOLS.includes(name)) return false;
    this.finish();
    if (name !== 'pan') this.lastTool = name;
    this.state.tool = name === 'pan' ? 'hand' : `blocks-${name}`;
    if (name !== 'select') this.selection = null;
    this.sync(); this.onUI(); this.onOverlayRender();
    return true;
  }

  sync() {
    if (!this.active) return;
    const tool = this.tool;
    this.overlay.style.cursor = tool === 'pan' ? 'grab' : tool === 'pick' ? 'copy' : 'crosshair';
  }

  /** The stage header's line under the inspector's name: which key the edit lands in (the drawing layer's wording). */
  get exposureMessage() {
    const layer = this.layer, track = layer && this.editor.report._styk?.layerSheet?.tracks?.[layer.id];
    const keys = track?.keys ?? [], tick = this.editor.tick;
    let at = -1;
    for (let i = 0; i < keys.length && keys[i].tick <= tick; i++) at = i;
    if (at < 0 || tick >= (track?.end ?? 0)) return {key: 'drawingController.noExposure', params: {}};
    const key = keys[at], end = keys[at + 1]?.tick ?? track.end;
    const blank = key.empty ?? (key.value?.frameId === null);
    return {key: 'drawingController.exposure', params: {kind: {messageKey: blank ? 'drawingController.blank' : 'blocksWorld.blocks'}, start: key.tick + 1, end,
      hold: tick !== key.tick && !this.editor.autoKey ? {messageKey: 'drawingController.editingHold'} : ''}};
  }

  // ---------------------------------------------------------------------------
  // The blocks on offer and the current one

  /** Reads the blocks on offer (again after game art changed). */
  /** The blocks on offer, read the first time they are needed. */
  ensureSet() { return this.loading ?? this.loadSet(); }
  /** After a change to the game art: one read of the blocks once the change has settled and no connection is running. */
  reloadSoon(service) {
    clearTimeout(this.reloadTimer);
    this.reloadTimer = setTimeout(() => { if (service.busy) this.reloadSoon(service); else { this.effects.forgetCracks(); this.loadSet(); } }, 400);
  }
  loadSet() {
    const reading = (async () => {
      let service = null;
      try { service = await gameArt(); } catch { service = null; }
      // Game art connected, removed or reordered: read again once the store is quiet (never during a connection's progress).
      if (service && !this.watching) this.watching = service.on?.('changed', () => this.reloadSoon(service));
      const set = await loadBlocks(service);
      if (this.loading !== reading) return;
      this.set = set;
      this.hotbar.load(this.settingsValue('blocksHotbar'), set);
      if (this.current && !set.byId.has(this.current.id) && !this.paletteValue(this.current.id)) this.current = null;
      if (!this.current) { const first = this.hotbar.ids[this.slot] ?? null; if (first) this.current = this.describe(first); }
      this.prepare()?.catch?.(() => {});
      this.chip.update(); this.palette?.setSet(set); this.onUI();
    })();
    this.loading = reading;
    reading.catch(error => this.onError(error));
    return reading;
  }

  /** Offers `blocks` (block-catalogue.mjs's shape) instead of what game art gives: a page that measures or tests the palette. */
  useBlocks(blocks) {
    this.set = makeSet(blocks, {source: 'plain'});
    this.loading = Promise.resolve(this.set);   // a read already under way does not replace these
    this.chip.update(); this.hotbar.update(); this.palette?.setSet(this.set); this.onUI();
  }

  /** `{id, name, block}` for a block id: the set's block, or the document's palette entry of that id. */
  describe(id) {
    const block = this.set?.byId.get(id) ?? null;
    if (block) return {id, name: blockName(block), block};
    const entry = this.editor.report._styk?.blockPalette?.find(item => item.id === id);
    return entry ? {id, name: entry.name, block: null, mean: entry.mean} : null;
  }

  /** The cell value of the palette entry `id` (its index plus one), or 0 when the document's palette lacks it. */
  paletteValue(id) {
    const palette = this.editor.report._styk?.blockPalette ?? [];
    if (this.paletteIndex.palette !== palette) this.paletteIndex = {palette, ids: new Map(palette.map((entry, i) => [entry.id, i + 1]))};
    return this.paletteIndex.ids.get(id) ?? 0;
  }

  /**
   * Makes `block` the current block: it goes into the active hotbar slot (or its own slot when it has one), joins the
   * recent blocks and, the first time, the document's palette, so the first stroke already shows it.
   */
  async choose(block, {slot = null} = {}) {
    if (!block) return;
    const id = block.id;
    const at = this.hotbar.ids.indexOf(id);
    if (slot !== null) this.hotbar.set(slot, id);
    else if (at >= 0) this.slot = at;
    else {
      const empty = this.hotbar.ids.indexOf(null);
      if (empty >= 0) this.slot = empty;
      this.hotbar.set(this.slot, id);
    }
    if (slot !== null) this.slot = slot;
    this.current = {id, name: blockName(block), block};
    this.remember(id);
    this.saveHotbar();
    this.chip.update(); this.hotbar.update(); this.palette?.update(); this.onUI();
    return this.ensureInPalette(this.current);
  }

  /** Makes the current block's palette entry ahead of its first use (a plain block's at once). */
  prepare(current = this.current) {
    if (!current?.block || current.record || this.paletteValue(current.id)) return this.records.get(current?.id) ?? Promise.resolve(current?.record ?? null);
    if (current.block.plain) { current.record = plainRecord(current.block); return Promise.resolve(current.record); }
    let pending = this.records.get(current.id);
    if (!pending) {
      pending = blockRecord(current.block, this.set);
      this.records.set(current.id, pending);
      pending.finally(() => this.records.delete(current.id)).catch(() => {});
    }
    return pending.then(record => { current.record = record; return record; });
  }

  /** The current block's palette entry when it is made and the palette lacks it (a new block layer adds it in its own step). */
  readyRecord() {
    const current = this.current;
    if (!current?.block || this.paletteValue(current.id)) return null;
    if (!current.record && current.block.plain) current.record = plainRecord(current.block);
    return current.record ?? null;
  }

  /** Adds the current block to the document's palette when a person chooses it (one history step), so the first stroke shows it. */
  async ensureInPalette(current) {
    if (!current?.block || this.paletteValue(current.id)) return this.paletteValue(current?.id);
    const inProject = blockEditGuard(this.editor);
    const record = await this.prepare(current);
    return inProject() ? this.addToPalette(current, record) : 0;
  }
  addToPalette(current, record) {
    if (this.paletteValue(current.id) || !record) return this.paletteValue(current.id);
    try { this.editor.addBlockDefinitions([record]); } catch (error) { this.onError(error); return 0; }
    this.onUI();
    return this.paletteValue(current.id);
  }

  /**
   * The block a gesture places: its palette value. A current block the palette lacks yet (the hotbar's block when Draw
   * opened) is added first, so the draft draws it; null while its picture is still being read.
   */
  blockArgument() {
    const current = this.current;
    if (!current) return null;
    const value = this.paletteValue(current.id);
    if (value) return value;
    if (!current.record) this.prepare(current);
    return current.record ? this.addToPalette(current, current.record) || null : null;
  }

  /** A slot chosen by its key or a click: its block becomes the current one. */
  chooseSlot(index) {
    if (index < 0 || index >= HOTBAR_SLOTS) return;
    this.slot = index;
    const id = this.hotbar.ids[index];
    if (id) { const described = this.describe(id); if (described) { this.current = described; this.remember(id); this.ensureInPalette(described).catch(error => this.onError(error)); } }
    this.chip.update(); this.hotbar.update(); this.palette?.update(); this.onUI();
  }

  /** A Library block card: selects it for painting, making or selecting a block layer and opening Draw when needed. */
  async chooseFromLibrary(entry) {
    const current = blockEditGuard(this.editor);
    const app = globalThis.window?.styk;
    if (!this.active) {
      await openBlockLayer({editor: this.editor, app});
    }
    if (!this.set) await this.ensureSet();
    if (!current()) return;
    const block = this.set?.byId.get(entry.key) ?? null;
    if (!block) { this.onStatus?.(interfaceText('blocksWorld.blockNotOnOffer', {name: entry.name}), 'blocksWorld.blockNotOnOffer', {name: entry.name}); return; }
    if (!PAINTING.has(this.tool)) this.setTool('place');
    await this.choose(block);
  }

  remember(id) {
    const recent = [id, ...(this.settingsValue('blocksRecent') ?? []).filter(other => other !== id)].slice(0, RECENT);
    this.commitSettings({blocksRecent: recent});
  }
  saveHotbar() { this.commitSettings({blocksHotbar: [...this.hotbar.ids]}); }
  settingsValue(key) { return this.state.settings?.[key]; }
  commitSettings(patch) {
    const settings = globalThis.window?.styk?.settingsUI;
    if (settings?.commit) settings.commit(patch); else Object.assign(this.state.settings ??= {}, patch);
  }

  // ---------------------------------------------------------------------------
  // The grid of the layer

  /** The active layer's grid: `{cell, ox, oy}` in scene units. */
  grid(layer = this.layer) {
    const blocks = layer?.blocks;
    return blocks ? {cell: blocks.cell, ox: blocks.origin?.x ?? 0, oy: blocks.origin?.y ?? 0} : null;
  }
  /** The cell of a layer point (a point on a border belongs to the cell right of it and below it, as the engine's). */
  cellAt(point, grid = this.grid()) {
    return {x: Math.floor((point.x - grid.ox) / grid.cell), y: Math.floor((point.y - grid.oy) / grid.cell)};
  }
  /** The middle of a cell, in layer units. */
  cellMiddle(cell, grid = this.grid()) { return [grid.ox + (cell.x + .5) * grid.cell, grid.oy + (cell.y + .5) * grid.cell]; }
  /** The pointer's point in the layer's own units (the editing stage shows no parallax). */
  point(event) { return this.drawing.point(event); }

  // ---------------------------------------------------------------------------
  // Pointer

  /** One of the stage's pointer events while a block tool is active (the drawing controller hands them over). */
  handle(event) {
    event.stopImmediatePropagation();
    if (event.type === 'pointerdown') event.preventDefault();
    try {
      switch (event.type) {
        case 'pointerdown': return this.down(event);
        case 'pointermove': case 'pointerrawupdate': return this.move(event);
        default: return this.up(event);
      }
    } catch (error) { this.dropGesture(); this.onError(error); }
  }

  down(event) {
    if (this.gesture) return;
    if (this.state.playing) return;
    const layer = this.layer, grid = this.grid(layer);
    if (!layer || !grid) return;
    const tool = this.tool, button = event.button, point = this.point(event);
    if (button !== 0 && button !== 2 && button !== 5) return;
    this.beforeEdit?.();
    this.viewport.focus({preventScroll: true});
    const capture = () => { try { this.overlay.setPointerCapture(event.pointerId); } catch { /* the pointer is gone */ } };
    const base = {id: event.pointerId, layer: layer.id, start: point, last: point, moved: false};
    // Alt while placing, and the Pick tool, pick the block under the pointer.
    if (tool === 'pick' || (event.altKey && ['place', 'box', 'fill'].includes(tool) && button === 0)) { this.pick(point); return; }
    if (tool === 'fill') { if (button === 0) this.fill(point); return; }
    if (tool === 'select') return this.downSelect(event, base, capture);
    if (tool !== 'place' && tool !== 'break' && tool !== 'box') return;
    // Animated: a click makes the effect clip and its key at the playhead; a drag adds a clip for each further cell it crosses.
    const animated = tool === 'box' ? null : this.effects.animatedFor(tool, button);
    if (animated) {
      const block = animated === 'place' ? this.blockArgument() : null;
      if (animated === 'place' && !block) { this.say('blocksWorld.chooseABlock'); return; }
      capture();
      this.gesture = {...base, kind: 'animated', tool: animated, block, tick: this.editor.tick, cells: [this.cellAt(point, grid)]};
      this.onOverlayRender();
      return;
    }
    const erase = tool === 'break' || button === 2 || button === 5;
    const block = erase ? null : this.blockArgument();
    if (!erase && !block) { this.say('blocksWorld.chooseABlock'); return; }
    const kind = tool === 'box' ? 'box' : 'stroke';
    this.editor.beginBlockPaint({layer: layer.id, tool: tool === 'box' ? 'box' : erase ? 'break' : 'place', ...(block ? {block} : {})});
    capture();
    this.gesture = {...base, kind, erase, points: [], frame: 0, steps: [], revision: this.editor.revision};
    if (kind === 'stroke') {
      const last = this.lastPoint;
      // Shift continues from where the last stroke ended, in a straight line.
      if (event.shiftKey && last?.layer === layer.id) this.gesture.points.push([last.point.x, last.point.y]);
      this.gesture.points.push([point.x, point.y]);
    } else this.gesture.corners = [point, point];
    this.flush();
    this.onRender();
  }

  downSelect(event, base, capture) {
    const point = this.point(event), cell = this.cellAt(point), s = this.selection;
    const inside = s && s.layer === base.layer && cell.x >= s.x0 && cell.x <= s.x1 && cell.y >= s.y0 && cell.y <= s.y1;
    capture();
    if (inside && event.button === 0) {
      const copy = this.copy || event.altKey;
      const landed = this.editor.beginBlockMove({layer: base.layer, cells: {x0: s.x0, y0: s.y0, x1: s.x1, y1: s.y1}, copy});
      this.gesture = {...base, kind: 'move', copy, rect: landed ?? s, frame: 0};
      return;
    }
    this.gesture = {...base, kind: 'marquee', from: cell, to: cell};
    this.onOverlayRender();
  }

  move(event) {
    const g = this.gesture;
    if (!g || g.id !== event.pointerId) {
      if (event.type === 'pointerrawupdate') return;
      const grid = this.grid();
      const cell = grid ? this.cellAt(this.point(event), grid) : null;
      if (cell?.x !== this.hover?.x || cell?.y !== this.hover?.y) { this.hover = cell; this.onOverlayRender(); }
      return;
    }
    if (event.type === 'pointerrawupdate' && g.kind !== 'stroke') return;
    if (g.kind === 'animated') {
      const point = this.point(event), cell = this.cellAt(point);
      g.last = point; this.hover = cell;
      if (g.cells.length < 64 && !g.cells.some(c => c.x === cell.x && c.y === cell.y)) g.cells.push(cell);
      this.onOverlayRender();
      return;
    }
    const samples = g.kind === 'stroke' ? (event.getCoalescedEvents?.() ?? []) : [];
    for (const sample of samples.length ? samples : [event]) {
      if (g.kind === 'stroke' && sample.timeStamp <= (g.time ?? -Infinity)) continue;
      g.time = sample.timeStamp;
      const point = this.point(sample);
      g.last = point;
      if (g.kind === 'stroke') g.points.push([point.x, point.y]);
    }
    if (Math.hypot(g.last.x - g.start.x, g.last.y - g.start.y) > 0) g.moved = true;
    if (g.kind === 'box') g.corners = [g.start, g.last];
    if (g.kind === 'marquee') { const to = this.cellAt(g.last); if (to.x !== g.to.x || to.y !== g.to.y) { g.to = to; this.onOverlayRender(); } return; }
    const grid = this.grid(), cell = grid ? this.cellAt(g.last, grid) : null;
    if (cell && (cell.x !== this.hover?.x || cell.y !== this.hover?.y)) this.hover = cell;
    this.schedule();
  }

  up(event) {
    const g = this.gesture;
    if (!g || g.id !== event.pointerId) return;
    this.finish();
  }

  /** Sends what the pointer did since the last frame, once a frame. */
  schedule() {
    const g = this.gesture;
    if (!g || g.frame) return;
    g.frame = requestAnimationFrame(() => { g.frame = 0; if (this.gesture === g) { this.flush(); this.onRender(); } });
  }

  flush() {
    const g = this.gesture;
    if (!g) return;
    if (g.kind === 'stroke' && g.points.length) {
      // The engine joins each update's points to the last point it was given.
      const started = performance.now();
      this.editor.updateBlockPaint({points: g.points});
      if (g.steps.length < 4096) g.steps.push(performance.now() - started);
      g.points = [];
    } else if (g.kind === 'box') this.editor.updateBlockPaint({corners: g.corners.map(p => [p.x, p.y])});
    else if (g.kind === 'move') {
      const landed = this.editor.updateBlockMove({dx: g.last.x - g.start.x, dy: g.last.y - g.start.y});
      if (landed) g.rect = landed;
    }
  }

  /** Ends the gesture: lands it as one history step. */
  finish() {
    const g = this.gesture;
    if (!g) return;
    cancelAnimationFrame(g.frame);
    this.gesture = null;
    try { if (this.overlay.hasPointerCapture?.(g.id)) this.overlay.releasePointerCapture(g.id); } catch { /* released */ }
    try {
      if (g.kind === 'stroke' || g.kind === 'box') {
        this.flush0(g);
        // What the last gesture cost (the performance scenarios read it): its steps, what was published while it lasted, its commit.
        const published = this.editor.revision - g.revision, committing = performance.now();
        this.editor.commitBlockPaint();
        const steps = [...(g.steps ?? [])].sort((a, b) => a - b);
        this.lastGesture = {kind: g.kind, steps: steps.length, step: steps[steps.length >> 1] ?? 0, stepMax: steps.at(-1) ?? 0, published, commit: performance.now() - committing};
        if (g.kind === 'stroke') this.lastPoint = {layer: g.layer, point: g.last};
      } else if (g.kind === 'move') {
        this.flush0(g);
        if (g.moved) {
          this.editor.commitBlockMove();
          this.selection = {layer: g.layer, ...ordered(g.rect)};
        } else this.editor.cancelBlockMove();
      } else if (g.kind === 'animated') {
        this.effects.make(g.tool, {layer: g.layer, cells: g.cells, tick: g.tick, block: g.block})
          .then(() => { this.onUI(); this.onRender(); this.onOverlayRender(); }, error => this.onError(error));
      } else if (g.kind === 'marquee') {
        const rect = ordered({x0: g.from.x, y0: g.from.y, x1: g.to.x, y1: g.to.y});
        this.selection = g.moved || this.tileAt(g.from)?.value ? {layer: g.layer, ...rect} : null;
      }
    } catch (error) {
      try { if (g.kind === 'move') this.editor.cancelBlockMove(); else if (g.kind !== 'marquee' && g.kind !== 'animated') this.editor.cancelBlockPaint(); } catch { /* nothing open */ }
      this.onError(error);
    }
    this.onUI(); this.onRender(); this.onOverlayRender();
  }
  /** What the pointer did since the last frame, sent before the gesture ends. */
  flush0(g) { const current = this.gesture; this.gesture = g; try { this.flush(); } finally { this.gesture = current; } }

  /** Drops the gesture: Escape, a pinch, another document. The engine drops its draft with it. */
  cancel() {
    const g = this.gesture;
    if (!g) return false;
    cancelAnimationFrame(g.frame);
    this.gesture = null;
    try { if (this.overlay.hasPointerCapture?.(g.id)) this.overlay.releasePointerCapture(g.id); } catch { /* released */ }
    try { if (g.kind === 'move') this.editor.cancelBlockMove(); else if (g.kind !== 'marquee' && g.kind !== 'animated') this.editor.cancelBlockPaint(); } catch { /* the engine already dropped it */ }
    this.cancelledAt = performance.now();
    this.onRender(); this.onOverlayRender();
    return true;
  }
  /** The engine dropped the gesture (undo, a new document): forget it here too. */
  dropGesture() {
    const g = this.gesture;
    if (!g) return;
    cancelAnimationFrame(g.frame);
    this.gesture = null;
    try { if (this.overlay.hasPointerCapture?.(g.id)) this.overlay.releasePointerCapture(g.id); } catch { /* released */ }
    this.onOverlayRender();
  }
  /** Escape after a cancelled gesture (or with none): the selection goes. */
  deselect() {
    if (performance.now() - this.cancelledAt < 50 || !this.selection) return false;
    this.selection = null; this.onUI(); this.onOverlayRender();
    return true;
  }

  // ---------------------------------------------------------------------------
  // Single edits

  /** Re-read the cell on the active layer at the playhead. Never materialise the grid in the interface. */
  tileAt(cell) {
    const grid = this.grid();
    if (!grid) return null;
    const [x, y] = this.cellMiddle(cell, grid);
    return this.editor._shown?.blockAt?.({layer: this.layer.id, x, y}) ?? null;
  }

  get selectedTile() {
    const s = this.selection;
    if (this.tool !== 'select' || !s || s.layer !== this.layer?.id || s.x0 !== s.x1 || s.y0 !== s.y1) return null;
    const hit = this.tileAt({x: s.x0, y: s.y0});
    return hit?.value ? {layer: s.layer, x: s.x0, y: s.y0, expected: hit.value, name: hit.name || hit.id, tick: this.editor.tick} : null;
  }

  /** Animate's canvas context menu can promote a tile without switching tools or opening its layer first.
   * Check only on that explicit click, from front to back. Other figures keep priority. */
  tileMenu({x, y}) {
    const editor = this.editor;
    for (const layer of [...(editor.layers ?? [])].reverse()) {
      if (!isBlockLayer(layer) || layer.visible === false || layer.locked) continue;
      const hit = editor._shown?.blockAt?.({layer: layer.id, x, y});
      if (!hit?.value) continue;
      const tile = {layer: layer.id, x: hit.cell[0], y: hit.cell[1], expected: hit.value, name: hit.name || hit.id, tick: editor.tick};
      const current = blockEditGuard(editor, {unchanged: true});
      return [{label: interfaceText('blocksWorld.tileAt', tile), labelKey: 'blocksWorld.tileAt', labelParams: tile},
        {icon: 'block', label: interfaceText('blocksWorld.convertEntity'), labelKey: 'blocksWorld.convertEntity',
          run: () => { if (current()) return this.convertTile(tile); }}, null];
    }
    return [];
  }

  /** Promotion changes the selected track. Follow the new figure into Animate, ready to pose. */
  async convertTile(fromMenu = null) {
    const tile = fromMenu ?? this.selectedTile;
    if (!tile || this.converting) return false;
    this.converting = true;
    const s = this.selection, current = blockEditGuard(this.editor, {unchanged: true}), active = this.editor.activeLayerId;
    try {
      const cracks = await this.effects.cracksEntry();
      // The pack may have loaded asynchronously. Never convert on a new playhead, layer or document.
      if (!current() || active !== this.editor.activeLayerId || this.editor.tick !== tile.tick) return false;
      if (fromMenu ? this.drawing.active : s !== this.selection || !this.selectedTile) return false;
      this.beforeEdit?.();
      const object = this.editor.convertBlockEntity({...tile, cracks});
      const app = globalThis.window?.styk;
      const id = this.editor.layerForUid(object.unique_id);
      this.selection = null;
      if (!fromMenu) await app?.studio?.changeMode?.('animate');
      if (app?.state) app.state.selectedTrackId = id;
      app?.timeline?.selectTrack?.(id);
      this.editor.select(object.unique_id, -1);
      this.onUI(); this.onRender(); this.onOverlayRender();
      return true;
    } catch (error) {
      this.onError(error);
      return false;
    } finally { this.converting = false; }
  }

  pick(point) {
    const layer = this.layer;
    const found = this.editor._shown?.blockAt?.({layer: layer.id, x: point.x, y: point.y});
    if (!found?.value) return;
    const block = this.set?.byId.get(found.id);
    if (block) { this.choose(block); return; }
    // A block of the document that is not on offer (one a build brought in, another pack's): it is painted by its value.
    this.current = {id: found.id, name: found.name ?? found.id, block: null};
    this.hotbar.set(this.slot, found.id); this.saveHotbar(); this.remember(found.id);
    this.chip.update(); this.hotbar.update(); this.palette?.update(); this.onUI();
  }

  fill(point) {
    const block = this.blockArgument();
    if (!block) { this.say('blocksWorld.chooseABlock'); return; }
    const changed = this.editor.fillBlocks({layer: this.layer.id, x: point.x, y: point.y, block, mode: this.fillMode});
    if (changed === false && this.fillMode === 'air') this.say('blocksWorld.fillAirOnABlock');
    this.onUI(); this.onRender();
  }

  /** The selection's commands (its tool options and keys). */
  selectionCommand(name) {
    const s = this.selection;
    if (!s || this.gesture) return false;
    const cells = {x0: s.x0, y0: s.y0, x1: s.x1, y1: s.y1};
    if (name === 'delete') this.editor.clearBlocks({layer: s.layer, cells});
    else if (name === 'flip-x' || name === 'flip-y') {
      this.editor.beginBlockMove({layer: s.layer, cells, flip: {x: name === 'flip-x', y: name === 'flip-y'}});
      this.editor.commitBlockMove();
    } else if (name === 'select-all') return false;
    else return false;
    this.onUI(); this.onRender(); this.onOverlayRender();
    return true;
  }

  say(key, params = {}) { this.onStatus?.(interfaceText(key, params), key, params); }

  // ---------------------------------------------------------------------------
  // Keys (the `blocks` hotkey scope) and the view

  /** A key command while a block tool is active; true when handled. */
  hotkey(id) {
    const tool = toolOf(id);
    if (tool && BLOCK_TOOLS.includes(tool)) { this.setTool(tool); return true; }
    const slot = /^blocks-slot-(\d)$/.exec(id);
    if (slot) { this.chooseSlot(Number(slot[1]) - 1); return true; }
    if (id === 'delete' && this.selection) return this.selectionCommand('delete');
    if (id === 'zoom-selection') return this.fitWorld();
    return false;
  }

  /** Fit selection with a block layer: frames the blocks the key on show holds (or the selection). */
  fitWorld() {
    const layer = this.layer;
    if (!layer) return false;
    let box = null;
    const s = this.selection, grid = this.grid(layer);
    if (s && grid) box = {minX: grid.ox + s.x0 * grid.cell, minY: grid.oy + s.y0 * grid.cell, maxX: grid.ox + (s.x1 + 1) * grid.cell, maxY: grid.oy + (s.y1 + 1) * grid.cell};
    else {
      for (const g of this.editor.geometry?.objects?.values?.() ?? []) {
        if (g && this.editor.layerForUid(g.obj.unique_id) === layer.id && g.bounds) { box = g.bounds; break; }
      }
    }
    if (!box || !(box.maxX > box.minX)) { this.say('blocksWorld.nothingToFit'); return true; }
    const view = this.state.view, w = this.viewport.clientWidth, h = this.viewport.clientHeight;
    const scale = Math.max(0.001, Math.min(100, Math.min((w - 80) / (box.maxX - box.minX), (h - 80) / (box.maxY - box.minY))));
    view.scale = scale;
    view.x = 0; view.y = 0;
    const centre = worldToScreen({x: (box.minX + box.maxX) / 2, y: (box.minY + box.maxY) / 2}, this.viewOptions());
    view.x = w / 2 - centre.x; view.y = h / 2 - centre.y;
    this.drawing.onView(); this.onRender(); this.onOverlayRender();
    return true;
  }
  viewOptions() { return {report: this.editor.report, frame: this.editor.evaluatedFrame, view: this.state.view, cameraEnabled: false}; }

  /** The grid the canvas's Grid draws while a block layer is selected: the layer's cells, over the whole stage. */
  gridCells() {
    const grid = this.grid();
    return grid ? {spacing: grid.cell, x: grid.ox, y: grid.oy} : null;
  }

  // ---------------------------------------------------------------------------
  // The overlay: the cell under the pointer, a box or selection in progress, the selection

  overlayDraw(ctx) {
    const grid = this.grid();
    if (!grid) return;
    const view = this.viewOptions();
    const corners = ({x0, y0, x1, y1}) => [[x0, y0], [x1 + 1, y0], [x1 + 1, y1 + 1], [x0, y1 + 1]]
      .map(([x, y]) => worldToScreen({x: grid.ox + x * grid.cell, y: grid.oy + y * grid.cell}, view));
    const path = rect => { const points = corners(rect); ctx.beginPath(); points.forEach((p, i) => (i ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y))); ctx.closePath(); };
    ctx.save();
    const g = this.gesture;
    // A selection, and one being dragged out or moved: Draw's pixel selection (a white line under a blue dashed one).
    const selected = g?.kind === 'marquee' ? ordered({x0: g.from.x, y0: g.from.y, x1: g.to.x, y1: g.to.y}) : g?.kind === 'move' ? ordered(g.rect)
      : this.tool === 'select' && this.selection?.layer === this.editor.activeLayerId ? this.selection : null;
    if (selected) {
      path(selected); ctx.setLineDash([]); ctx.lineWidth = 1.5; ctx.strokeStyle = 'rgba(255,255,255,.9)'; ctx.stroke();
      ctx.setLineDash([4, 4]); ctx.lineWidth = 1; ctx.strokeStyle = '#2878ed'; ctx.stroke();
    }
    // The cells an Animated click or drag will break or place: each one's outline, as a box in progress is drawn.
    if (g?.kind === 'animated') {
      ctx.setLineDash([]); ctx.lineWidth = 1; ctx.strokeStyle = '#0d99ff';
      for (const cell of g.cells) { path({x0: cell.x, y0: cell.y, x1: cell.x, y1: cell.y}); ctx.stroke(); }
    }
    // A box in progress: the marquee's outline around the cells it covers.
    if (g?.kind === 'box') {
      const a = this.cellAt(g.corners[0], grid), b = this.cellAt(g.corners[1], grid);
      path(ordered({x0: a.x, y0: a.y, x1: b.x, y1: b.y})); ctx.setLineDash([]); ctx.lineWidth = 1; ctx.strokeStyle = '#0d99ff'; ctx.stroke();
    }
    // The cell under the pointer: the brush ring's two lines, quiet, never while panning.
    const panning = this.state.drag?.kind === 'pan' || this.state.space || this.tool === 'pan';
    if (this.hover && !panning && g?.kind !== 'marquee' && g?.kind !== 'move' && !this.state.playing) {
      const scale = Math.hypot(view.view.scale ?? 1, 0) * grid.cell;
      if (scale >= 3) {
        path({x0: this.hover.x, y0: this.hover.y, x1: this.hover.x, y1: this.hover.y});
        ctx.setLineDash([]); ctx.lineWidth = 3; ctx.strokeStyle = 'rgba(255,255,255,.75)'; ctx.stroke();
        ctx.lineWidth = 1; ctx.strokeStyle = 'rgba(34,34,40,.85)'; ctx.stroke();
      }
    }
    ctx.restore();
  }

  // ---------------------------------------------------------------------------
  // The stage header's options and Properties

  /** What the stage header's tool options are built for: they are made again when this changes. */
  optionsKey() {
    const suffix = this.tool === 'place' ? `:${this.effects.settings.place.on}` : this.selectedTile ? ':tile' : '';
    return `blocks:${this.tool}:${this.tool === 'select' && Boolean(this.selection)}${suffix}`;
  }

  /** The tool's options (ui/tool-options.mjs descriptors). */
  toolOptions() {
    const tool = this.tool, say = key => interfaceText(key);
    const current = {id: 'blocks-current', kind: 'custom', label: say('blocksWorld.currentBlock'), labelKey: 'blocksWorld.currentBlock', element: this.chip.element};
    const hotbar = {id: 'blocks-hotbar', kind: 'custom', label: say('blocksWorld.hotbar'), labelKey: 'blocksWorld.hotbar', element: this.hotbar.element, fold: 1};
    if (tool === 'place') return [[current, hotbar], ...this.effects.options('place')];
    if (tool === 'break') return [{id: 'blocks-select-entity', kind: 'button', icon: 'select-cells', showLabel: true,
      label: say('blocksWorld.selectToAnimate'), labelKey: 'blocksWorld.selectToAnimate', tip: say('blocksWorld.selectTip'), tipKey: 'blocksWorld.selectTip'}];
    if (tool === 'box' || tool === 'pick') return [[current, hotbar]];
    if (tool === 'fill') return [[current, hotbar], {id: 'blocks-fill-mode', kind: 'segmented', label: say('blocksWorld.fillMode'), labelKey: 'blocksWorld.fillMode', value: this.fillMode, fold: 2,
      options: [{value: 'same', label: say('blocksWorld.replaceSame'), labelKey: 'blocksWorld.replaceSame'}, {value: 'air', label: say('blocksWorld.fillAir'), labelKey: 'blocksWorld.fillAir'}]}];
    if (tool === 'select' && this.selection) return [
      ...(this.selectedTile ? [{id: 'blocks-convert', kind: 'button', icon: 'block', accent: true, showLabel: true,
        label: say('blocksWorld.convertEntity'), labelKey: 'blocksWorld.convertEntity', tip: say('blocksWorld.convertTip'), tipKey: 'blocksWorld.convertTip'}] : []), [
      {id: 'blocks-copy', kind: 'toggle', icon: 'duplicate', label: say('blocksWorld.copyOnMove'), labelKey: 'blocksWorld.copyOnMove', tip: say('blocksWorld.copyOnMoveTip'), tipKey: 'blocksWorld.copyOnMoveTip', pressed: this.copy},
      {id: 'blocks-flip-x', kind: 'button', icon: 'flip', label: say('blocksWorld.flipHorizontally'), labelKey: 'blocksWorld.flipHorizontally'},
      {id: 'blocks-flip-y', kind: 'button', icon: 'flip-vertical', label: say('blocksWorld.flipVertically'), labelKey: 'blocksWorld.flipVertically'},
    ], {id: 'blocks-delete', kind: 'button', icon: 'trash', label: say('blocksWorld.deleteBlocks'), labelKey: 'blocksWorld.deleteBlocks', shortcut: 'Del'}];
    return [];
  }

  /** A tool option without a command changed (the stage header reports it). */
  toolOptionChange({id, value}) {
    if (id === 'blocks-select-entity') return this.setTool('select');
    if (id === 'blocks-convert') { void this.convertTile(); return true; }
    if (this.effects.change(this.tool, id, value)) { this.onUI(); return true; }
    if (id === 'blocks-fill-mode' && (value === 'same' || value === 'air')) { this.fillMode = value; this.onUI(); return true; }
    if (id === 'blocks-copy') { this.copy = typeof value === 'boolean' ? value : !this.copy; this.onUI(); return true; }
    if (id === 'blocks-flip-x' || id === 'blocks-flip-y' || id === 'blocks-delete') return this.selectionCommand(id.slice(7));
    return false;
  }

  /** Properties: the palette with a painting tool, the layer's settings with the others (block-layer-settings.mjs). */
  inspectorDescriptor(kit) { return blockInspector(this, kit); }
  /** The palette's element, made on first use (block-palette.mjs), mounted in its owned host after each render. */
  async mountPalette(root) {
    this.ensureSet();
    const host = root?.querySelector?.('[data-inspector-owned="blocks-palette"]');
    if (!host) return;
    if (!this.palette) {
      this.palette = new BlockPalette({tools: this});
      if (this.set) this.palette.setSet(this.set);
    }
    this.palette.mount(host);
  }
  /** New block layer (the Add menu's row), and a build file brought in (dropped, or File › Import): src/blocks/block-layers.mjs, build-dialog.mjs. */
  newLayer() { return newBlockLayer({editor: this.editor, app: globalThis.window?.styk}); }
  bringInBuild(file) { return bringInBuild(file, {editor: this.editor, app: globalThis.window?.styk}); }
  propertyValue(key) { return blockLayerValue(this, key); }
  /** The Tint field's colour picker, and the layer settings' actions (Clear darken and tint, Use current pack). */
  tintPicker(input) { return tintPicker(this, input); }
  action(name) { return blockLayerAction(this, name); }
  /** The words of the tool in use ("Place"). */
  toolNameKey() { return toolNameKey(this.tool); }
  propertySet(key, value, options) { return blockLayerChange(this, key, value, options); }

  destroy() { clearTimeout(this.reloadTimer); this.cancel(); this.events.abort(); this.unregister?.(); this.watching?.(); this.palette?.destroy(); }
}

