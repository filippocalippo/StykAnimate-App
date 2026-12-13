/**
 * Bringing in a build (docs/BLOCKS.md "Bringing in a build", docs/BUILDS.md): a `.schem`, `.schematic`, `.nbt` or
 * `.litematic` dropped on the stage or chosen through File › Import opens this small dialog from the app's kit. It
 * shows the build's size and the reader's preview of the slice, the view (Front, Back, Left, Right), the slice (what
 * shows from that side, or one layer of its depth), the layer it goes into (a new block layer, or the selected one), a
 * wall layer behind when it goes into a new layer, and how many blocks have no picture. **Bring in** reads the slice on
 * the build worker (src/blocks/builds.mjs) and lands it as one history step: the new layers and their blocks together.
 */
import {createDialog} from '../ui/ui-dialog.mjs';
import {icon} from '../icons.mjs';
import {appendLocalized, localizedAttribute, localizedText} from '../localization-bindings.mjs';
import {t as interfaceText} from '../localization.mjs';
import {appUI, blockEditGuard} from './app-context.mjs';
import {blockReaders} from './block-catalogue.mjs';
import {makeWorldLayer, nextBlockLayerName, openDraw, selectBlockLayer} from './block-layers.mjs';

const PREVIEW_DELAY = 120;
/** The extensions this dialog reads. */
export const BUILD_FILE = /\.(schem|schematic|nbt|litematic)$/i;

const element = (doc, tag, className, key = null, params = {}) => {
  const node = doc.createElement(tag);
  if (className) node.className = className;
  if (key) localizedText(node, key, params);
  return node;
};

/** A segmented control of the kit's look: `options` [{value, key}], one tab stop with the arrow keys. */
function segmented(doc, name, labelKey, options, value, onChange) {
  const root = element(doc, 'div', 'ui-segmented blocks-build-choice');
  root.dataset.size = 'sm';
  root.setAttribute('role', 'radiogroup');
  localizedAttribute(root, 'aria-label', labelKey);
  const buttons = options.map(option => {
    const button = element(doc, 'button', 'ui-segmented-item');
    button.type = 'button';
    button.setAttribute('role', 'radio');
    button.dataset.value = option.value;
    appendLocalized(button, element(doc, 'span', 'ui-label', option.key));
    button.addEventListener('click', () => { if (!button.disabled) set(option.value, true); });
    root.append(button);
    return button;
  });
  const set = (next, report = false) => {
    for (const button of buttons) {
      const on = button.dataset.value === next;
      button.setAttribute('aria-checked', String(on));
      button.tabIndex = on ? 0 : -1;
    }
    root.dataset.value = next;
    if (report) onChange(next);
  };
  root.addEventListener('keydown', event => {
    if (!['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
    event.preventDefault();
    const enabled = buttons.filter(button => !button.disabled), at = enabled.findIndex(button => button.dataset.value === root.dataset.value);
    const next = enabled[(at + (event.key === 'ArrowRight' ? 1 : -1) + enabled.length) % enabled.length];
    if (next) { set(next.dataset.value, true); next.focus(); }
  });
  set(value);
  return {root, set, buttons, get value() { return root.dataset.value; }};
}

/** A row: its label, then its control (the dialog's row grammar). */
function row(doc, labelKey, ...controls) {
  const line = element(doc, 'div', 'blocks-build-row');
  appendLocalized(line, element(doc, 'span', 'blocks-build-label', labelKey), ...controls);
  return line;
}

/** The file's name without its extension: the new layer's name. */
const baseName = name => String(name ?? '').replace(/\.[^.]+$/, '').slice(0, 120).trim();

/**
 * Opens the dialog for `file` and brings it in when the person says so. Resolves with the layer it went into, or null.
 * `app` is the app's `window.styk`; `read` stands in for readBuild in a test.
 */
export async function bringInBuild(file, {editor, app = globalThis.window?.styk, read = null} = {}) {
  const current = blockEditGuard(editor, {unchanged: true});
  const {readBuild, VIEWS} = await blockReaders();
  if (!current()) return null;
  read ??= readBuild;
  const doc = globalThis.document, ui = appUI();
  const tools = app?.drawing?.blocks ?? null;
  const target = tools?.layer ?? (() => { const layer = editor.getLayer?.(editor.activeLayerId); return layer?.blocks ? layer : null; })();
  const options = {view: 'front', slice: {mode: 'nearest'}, wall: false, into: 'new'};
  let preview = null, previewTimer = 0, previewRun = 0, depths = 1;

  const body = element(doc, 'div', 'blocks-build');
  const picture = element(doc, 'div', 'blocks-build-preview');
  const canvas = element(doc, 'canvas');
  canvas.setAttribute('role', 'img');
  localizedAttribute(canvas, 'aria-label', 'blocksWorld.build.previewLabel');
  picture.append(canvas);
  const facts = element(doc, 'p', 'blocks-build-facts');
  const view = segmented(doc, 'view', 'blocksWorld.build.view', VIEWS.map(value => ({value, key: `blocksWorld.build.view.${value}`})), options.view,
    value => { options.view = value; options.slice = options.slice.mode === 'layer' ? {mode: 'layer', depth: 0} : options.slice; depth.value = '0'; refresh(); });
  const slice = segmented(doc, 'slice', 'blocksWorld.build.slice', [{value: 'nearest', key: 'blocksWorld.build.nearest'}, {value: 'layer', key: 'blocksWorld.build.oneLayer'}], 'nearest',
    value => { options.slice = value === 'layer' ? {mode: 'layer', depth: Number(depth.value) || 0} : {mode: 'nearest'}; depthRow.hidden = value !== 'layer'; refresh(); });
  const depth = element(doc, 'input', 'ui-range blocks-build-depth');
  depth.type = 'range'; depth.min = '0'; depth.max = '0'; depth.step = '1'; depth.value = '0';
  localizedAttribute(depth, 'aria-label', 'blocksWorld.build.depth');
  const depthValue = element(doc, 'output', 'blocks-build-depth-value');
  depth.addEventListener('input', () => { options.slice = {mode: 'layer', depth: Number(depth.value)}; depthValue.textContent = String(Number(depth.value) + 1); refresh(); });
  const into = segmented(doc, 'into', 'blocksWorld.build.into', [{value: 'new', key: 'blocksWorld.build.newLayer'}, {value: 'selected', key: 'blocksWorld.build.selectedLayer'}], 'new',
    value => { options.into = value; wallRow.hidden = value !== 'new'; });
  if (!target) into.buttons[1].disabled = true;
  else localizedText(into.buttons[1].querySelector('.ui-label'), 'blocksWorld.build.intoLayer', {name: target.name});
  const wallLabel = element(doc, 'label', 'ui-check-row blocks-build-wall');
  const wall = element(doc, 'input', 'ui-checkbox');
  wall.type = 'checkbox';
  wall.addEventListener('change', () => { options.wall = wall.checked; refresh(); });
  appendLocalized(wallLabel, wall, element(doc, 'span', '', 'blocksWorld.build.wall'));
  const missing = element(doc, 'p', 'blocks-build-missing');
  missing.hidden = true;
  const depthRow = row(doc, 'blocksWorld.build.depth', depth, depthValue);
  depthRow.hidden = true;
  const wallRow = row(doc, 'blocksWorld.build.wallRow', wallLabel);
  appendLocalized(body, picture, facts, row(doc, 'blocksWorld.build.view', view.root), row(doc, 'blocksWorld.build.slice', slice.root), depthRow,
    row(doc, 'blocksWorld.build.into', into.root), wallRow, missing);

  const controller = new AbortController();
  const dialog = createDialog({
    size: 'sm', id: 'blocks-build', className: 'blocks-build-dialog', overlays: ui?.overlays ?? null, icon: name => icon(name), t: interfaceText,
    title: interfaceText('blocksWorld.build.title'), titleKey: 'blocksWorld.build.title', body,
    actions: [
      {label: interfaceText('common.cancel'), labelKey: 'common.cancel', cancel: true, variant: 'ghost', id: 'blocks-build-cancel'},
      {label: interfaceText('blocksWorld.build.bringIn'), labelKey: 'blocksWorld.build.bringIn', value: 'bring', variant: 'primary', id: 'blocks-build-go'},
    ],
    beforeClose: () => { controller.abort(); return true; },
    onSubmit: () => { void go(); return false; },
  });
  const primary = dialog.element.querySelector('#blocks-build-go');
  // Nothing to bring in until the reader has answered for the first time.
  primary.disabled = true;
  localizedText(facts, 'blocksWorld.build.reading');
  const fail = error => { dialog.setError(error?.messageKey ? {messageKey: error.messageKey, messageParams: error.messageParams ?? {}} : String(error?.message ?? error)); };

  function paint(result) {
    const data = result?.preview;
    if (!data?.width) { canvas.width = canvas.height = 1; return; }
    const ctx = canvas.getContext('2d');
    canvas.width = data.width; canvas.height = data.height;
    ctx.putImageData(new ImageData(new Uint8ClampedArray(data.data), data.width, data.height), 0, 0);
    const box = 240, scale = Math.max(1, Math.floor(Math.min(box / data.width, 150 / data.height)));
    canvas.style.inlineSize = `${data.width * scale}px`; canvas.style.blockSize = `${data.height * scale}px`;
  }
  function describe(result) {
    if (!result) return;
    depths = Math.max(1, result.depths ?? 1);
    depth.max = String(depths - 1);
    depthValue.textContent = String(Number(depth.value) + 1);
    localizedText(facts, 'blocksWorld.build.facts', {name: file.name ?? '', width: result.width, height: result.height, x: result.size.x, y: result.size.y, z: result.size.z});
    const count = result.counts?.missing ?? 0;
    missing.hidden = !count;
    if (count) localizedText(missing, 'blocksWorld.build.missing', {count});
    primary.disabled = !(result.counts?.cells > 0);
  }
  function refresh() {
    clearTimeout(previewTimer);
    previewTimer = setTimeout(async () => {
      const run = ++previewRun;
      try {
        const result = await read(file, {view: options.view, slice: options.slice, wall: options.wall, preview: true, signal: controller.signal});
        if (run !== previewRun) return;
        preview = result; dialog.setError(''); paint(result); describe(result);
      } catch (error) { if (run === previewRun && error?.code !== 'cancelled') fail(error); }
    }, PREVIEW_DELAY);
  }

  let landed = null;
  async function go() {
    if (!preview) return;
    dialog.setBusy(true); primary.disabled = true;
    localizedText(dialog.element.querySelector('.ui-dialog-meta') ?? facts, 'blocksWorld.build.reading');
    try {
      const layer = options.into === 'selected' ? target : null;
      const cell = layer?.blocks?.cell ?? Math.round((editor.report.canvas_height ?? 540) / 22.5);
      const origin = layer?.blocks?.origin ?? {x: 0, y: 0};
      // The build stands on the artboard: its middle at the artboard's middle, its lowest row near the bottom.
      const left = Math.round(((editor.report.canvas_width ?? 960) / 2 - origin.x) / cell - preview.width / 2);
      const ground = Math.round(((editor.report.canvas_height ?? 540) * .86 - origin.y) / cell);
      const result = await read(file, {view: options.view, slice: options.slice, wall: options.wall && !layer, left, ground, signal: controller.signal});
      if (controller.signal.aborted || !current()) { dialog.close('cancel'); return; }
      if (!result.world) throw Object.assign(new Error(''), {messageKey: 'blocksWorld.build.empty', messageParams: {}});
      const name = baseName(file.name) || nextBlockLayerName(editor);
      // One history step: the layers this makes and every block they get.
      editor.movieclipBatch(interfaceText('blocksWorld.build.historyLabel'), () => {
        let wallLayer = null;
        if (!layer && result.wall) {
          wallLayer = makeWorldLayer(editor, interfaceText('blocksWorld.build.wallName', {name}), {darken: 0.45});
          editor.importBlockWorld({layer: wallLayer.id, world: result.wall, blocks: result.blocks});
        }
        const into = layer ?? makeWorldLayer(editor, name);
        editor.importBlockWorld({layer: into.id, world: result.world, blocks: result.blocks});
        landed = into;
      });
      selectBlockLayer(editor, landed.id, app);
      const canUndo = blockEditGuard(editor, {unchanged: true});
      dialog.close('bring');
      await openDraw(app);
      const said = {name: file.name ?? name, count: result.counts?.cells ?? 0};
      ui?.toasts?.show?.({message: interfaceText('blocksWorld.build.done', said), messageKey: 'blocksWorld.build.done', messageParams: said,
        actions: [{label: interfaceText('blocksWorld.undo'), labelKey: 'blocksWorld.undo', run: () => canUndo() && app?.actions?.undo?.()}]});
    } catch (error) {
      if (error?.code !== 'cancelled') fail(error);
      dialog.setBusy(false); primary.disabled = false;
    }
  }

  refresh();
  const shown = dialog.showModal();
  try { await shown; } finally { controller.abort(); clearTimeout(previewTimer); }
  return landed;
}
