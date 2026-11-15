/**
 * A box figure's sections in Properties (docs/BLOCKS.md, "Box figures" › In the interface; experience.md §5.1):
 *
 * - **Facing** (the figure) and **Turn** (a selected part): the turn dial (box-dial.mjs) with the view's words beside it
 *   and a step either way; for a part, **Tilt** in the Order stepper's grammar ("Tilt ↓ 0° ↑"); the views a turn has
 *   (45° │ 22.5°) as a quiet choice. A part that carries the others (a torso) turns the whole figure, as a drag on it does.
 * - **Looks** (a mob): the choices the game art service lists for it (a baby, a coat, a profession, a colour), only those
 *   it has; each change is one history step that re-skins the figure.
 * - **Skin** (a player): the picture, Replace…, Classic │ Slim arms.
 * - Where the pictures came from, when that is not the pack in use now, with **Use current pack**.
 *
 * `boxSections(editor, context)` describes them (pure, synchronous: what needs the service is read once and kept, and the
 * inspector refreshes when it arrives); `installBoxSections(app)` wires them on the inspector by delegation and paints the
 * dials in place. Nothing in them shows key state.
 */
import {t as interfaceText} from '../localization.mjs';
import {escapeHTML, renderButton} from '../inspector-kit.mjs';
import {findFigureType} from '../figure-types.mjs';
import {gameArt} from './app-context.mjs';
import {dialMarkup, installDials, paintDial, viewDegrees} from './box-dial.mjs';
import {boxPicture, forgetPictures, keptPicture, poseDocument} from './box-pictures.mjs';
import {boxPose, createTurnTracker, degreesText, signedDegrees, turnTargetOf, turnWordsKey} from './box-turn.mjs';

/** The size of the inspector's dial in CSS pixels (its picture is the middle of it). */
const DIAL_PICTURE = 64;

// ---- what the service says of a figure's source, read once and kept

let requestRefresh = () => {};
const sources = new Map(); // `${pack}/${key}` -> {state: 'loading'|'ready'|'none', entry, choices, current, label}

/** The definition of the selected figure, and its box header. */
function selectedDefinition(editor) {
  const figure = editor.object && findFigureType(editor.report.figure_types, editor.object.figure_type_id);
  return figure?._styk?.box ? figure : null;
}

/** What the service knows of `source` (a mob's or an item's `{pack, key}`): its entry now, its looks and the packs' labels. */
function sourceInfo(source) {
  if (!source?.key || source.kind === 'own-skin') return null;
  const id = `${source.pack}/${source.key}`;
  let info = sources.get(id);
  if (info) return info;
  info = {state: 'loading'};
  sources.set(id, info);
  void (async () => {
    try {
      const service = await gameArt(), catalogue = await service.catalogue();
      const entry = catalogue.get(source.key) ?? null;
      const label = id => catalogue.packs.find(pack => pack.id === id)?.label ?? null;
      Object.assign(info, {state: entry ? 'ready' : 'none', entry, choices: entry?.kind === 'mob' ? service.looks(entry) : [],
        current: entry?.pack ?? null, label: label(source.pack), currentLabel: entry ? label(entry.pack) : null});
    } catch { info.state = 'none'; }
    requestRefresh();
  })();
  return info;
}
/** Forgets what the service said (the game art changed). */
export function forgetSources() { sources.clear(); }

/** The value a look has: what the figure's source chose, else the choice's default. */
const lookValue = (source, choice) => source?.look?.[choice.id] ?? choice.default;
/** Whether a choice shows: what it `requires` is chosen. */
const lookShown = (source, choice, choices) => !choice.requires || Object.entries(choice.requires).every(([id, value]) => {
  const other = choices.find(entry => entry.id === id);
  return other && String(lookValue(source, other)) === String(value);
});

/**
 * The look a figure whose source is `source` has once choice `choice` (one of the service's `looks`) is set to `raw` (what a
 * select, a switch or a swatch gives: text): the source's look with that value, as the choice's own kind of value.
 */
export function nextLook(source, choice, raw) {
  const value = typeof choice.default === 'number' && raw !== '' && Number.isFinite(Number(raw)) ? Number(raw) : raw;
  return {...(source?.look ?? {}), [choice.id]: value};
}

/** Whether the arms of a player's definition are slim (three texels wide). */
export function slimArms(definition) {
  const arm = definition.segments.find(segment => /arm/i.test(segment.name ?? '') && segment._stykBox?.cubes?.length);
  return Math.abs(arm?._stykBox.cubes[0].size?.[0] ?? 4) === 3;
}

// ---- descriptors

/** The words beside the dial: the view and its degrees. */
function turnSide(view, {stepLeft, stepRight}) {
  const degrees = view.turnDegrees ?? 0, key = turnWordsKey(degrees, 'viewLabel');
  return `<div class="box-turn-side"><span class="box-turn-view" data-i18n="${key}">${escapeHTML(interfaceText(key))}</span><span class="box-turn-degrees">${escapeHTML(degreesText(degrees))}</span>`
    + `<div class="box-turn-steps">${renderButton(stepLeft, {t: interfaceText}, {size: 'sm'})}${renderButton(stepRight, {t: interfaceText}, {size: 'sm'})}</div></div>`;
}

/** A pose's picture key: what the dial's middle shows (the figure or one part, in this pose). */
function pictureKey(definition, object, segment) {
  return JSON.stringify([definition.figure_type_id, definition.image_assets?.[0]?.data_url?.length ?? 0, segment ?? 'all', object._stykBox ?? null,
    (object.angles ?? []).map(angle => Math.round(angle * 1000)), object.image_text_flags ?? 0]);
}

/**
 * The core section of the selected box figure for the inspector, Facing (the figure) or Turn (`joint`: a part), first in its
 * context; [] when the selection is not one box figure.
 */
export function boxSections(editor, {joint = false} = {}) {
  if (editor.selectedUids?.size !== 1) return [];
  const definition = selectedDefinition(editor);
  if (!definition) return [];
  const pose = boxPose(editor);
  if (!pose) return [];
  const object = editor.object, segment = joint ? editor.figure?.segments?.[editor.selectedJoint]?.segment_id : null;
  const target = turnTargetOf(editor, pose, segment);
  const steps = pose.steps, index = target.view.turn % steps;
  const stepButton = direction => ({action: direction < 0 ? 'box-turn-left' : 'box-turn-right', icon: direction < 0 ? 'chevron-left' : 'chevron-right', tabindex: -1,
    label: interfaceText(direction < 0 ? 'blocksCharacters.turnLeft' : 'blocksCharacters.turnRight'), labelKey: direction < 0 ? 'blocksCharacters.turnLeft' : 'blocksCharacters.turnRight'});
  const name = target.whole ? interfaceText('blocksCharacters.facing') : interfaceText('blocksCharacters.turnOf', {name: target.part.name});
  const dial = dialMarkup({id: 'box-dial', name, index, steps, owned: 'box-dial', data: {
    turns: target.whole ? 'facing' : 'part', ...(target.whole ? {} : {segment: target.part.segment}), picture: pictureKey(definition, object, target.whole ? null : target.part.segment)}});
  const tilt = target.part && {kind: 'stepper-field', key: 'box_tilt', label: interfaceText('blocksCharacters.tilt'), labelKey: 'blocksCharacters.tilt', unit: '°',
    value: signedDegrees(target.tiltView.tiltDegrees), precision: 1,
    groupLabel: interfaceText('blocksCharacters.tiltOf', {name: target.part.name}), tip: interfaceText('blocksCharacters.tiltTip'), tipKey: 'blocksCharacters.tiltTip',
    data: {'box-segment': target.part.segment},
    down: {action: 'box-tilt-down', icon: 'step-down', label: interfaceText('blocksCharacters.tiltDown'), labelKey: 'blocksCharacters.tiltDown'},
    up: {action: 'box-tilt-up', icon: 'step-up', label: interfaceText('blocksCharacters.tiltUp'), labelKey: 'blocksCharacters.tiltUp'}};
  const views = {kind: 'segmented', mode: 'pressed', label: interfaceText('blocksCharacters.views'), labelKey: 'blocksCharacters.views', inline: Boolean(tilt), value: steps,
    description: interfaceText('blocksCharacters.viewsDescription'), descriptionKey: 'blocksCharacters.viewsDescription',
    options: [8, 16].map(count => ({value: count, label: interfaceText(count === 8 ? 'blocksCharacters.views8' : 'blocksCharacters.views16'), labelKey: count === 8 ? 'blocksCharacters.views8' : 'blocksCharacters.views16',
      tip: interfaceText(count === 8 ? 'blocksCharacters.views8Tip' : 'blocksCharacters.views16Tip'), tipKey: count === 8 ? 'blocksCharacters.views8Tip' : 'blocksCharacters.views16Tip', data: {'box-steps': count}}))};
  const turn = {id: 'box-turn', title: target.whole ? interfaceText('blocksCharacters.facing') : interfaceText('blocksCharacters.turn'), titleKey: target.whole ? 'blocksCharacters.facing' : 'blocksCharacters.turn',
    rows: [{kind: 'markup', html: `<div class="box-turn" data-section="box-turn-control">${dial}${turnSide(target.view, {stepLeft: stepButton(-1), stepRight: stepButton(1)})}</div>`},
      tilt ? {kind: 'grid', rows: [tilt, views]} : views]};
  return [turn];
}

/** The titled sections of the selected box figure, after its core ones: Looks (a mob), Skin (a player), where its pictures came from. */
export function boxLookSections(editor) {
  if (editor.selectedUids?.size !== 1) return [];
  const definition = selectedDefinition(editor);
  return definition ? looksSections(editor, definition) : [];
}

/** Looks (a mob), Skin (a player) and where the pictures came from. */
function looksSections(editor, definition) {
  const box = definition._styk.box, source = box.source ?? null;
  if (source?.kind === 'own-skin') {
    const slim = slimArms(definition), url = definition.image_assets?.[0]?.data_url;
    return [{id: 'box-skin', title: interfaceText('blocksCharacters.skin'), titleKey: 'blocksCharacters.skin', place: 'titled', rows: [
      {kind: 'markup', html: `<div class="box-skin-row">${typeof url === 'string' ? `<img class="box-skin-picture" alt="" src="${url}">` : ''}${renderButton({icon: 'image', text: true, variant: 'outline',
        label: interfaceText('blocksCharacters.replaceSkin'), labelKey: 'blocksCharacters.replaceSkin', data: {'box-replace-skin': ''}}, {t: interfaceText}, {size: 'sm'})}</div>`},
      {kind: 'segmented', mode: 'pressed', label: interfaceText('blocksCharacters.arms'), labelKey: 'blocksCharacters.arms', value: slim ? 'slim' : 'classic', options: ['classic', 'slim'].map(arms => ({
        value: arms, label: interfaceText(arms === 'slim' ? 'blocksCharacters.slim' : 'blocksCharacters.classic'), labelKey: arms === 'slim' ? 'blocksCharacters.slim' : 'blocksCharacters.classic', data: {'box-arms': arms}}))},
    ]}];
  }
  const info = sourceInfo(source);
  if (!info || info.state === 'loading') return [];
  const choices = info.choices ?? [];
  const shown = choices.filter(choice => lookShown(source, choice, choices));
  const elsewhere = info.state === 'ready' ? info.current !== source.pack : true;
  const from = elsewhere ? {kind: 'meta', text: info.label ? interfaceText('blocksCharacters.picturesFrom', {pack: info.label}) : interfaceText('blocksCharacters.picturesFromAnother'),
    textKey: info.label ? 'blocksCharacters.picturesFrom' : 'blocksCharacters.picturesFromAnother', textParams: info.label ? {pack: info.label} : {}} : null;
  const useCurrent = elsewhere && info.state === 'ready' ? [{label: interfaceText('blocksCharacters.useCurrentPack'), labelKey: 'blocksCharacters.useCurrentPack', text: true,
    tip: interfaceText('blocksCharacters.useCurrentPackTip', {pack: info.currentLabel ?? ''}), tipKey: 'blocksCharacters.useCurrentPackTip', tipParams: {pack: info.currentLabel ?? ''}, data: {'box-use-current': ''}}] : [];
  if (!shown.length && !from) return [];
  const rows = shown.map(choice => lookRow(source, choice));
  return [{id: 'box-looks', title: interfaceText(info.entry?.kind === 'mob' || !info.entry ? 'blocksCharacters.looks' : 'blocksCharacters.pictures'),
    titleKey: info.entry?.kind === 'mob' || !info.entry ? 'blocksCharacters.looks' : 'blocksCharacters.pictures', place: 'titled', open: Boolean(from), actions: useCurrent,
    rows: [...(from ? [from] : []), ...(rows.length ? [{kind: 'grid', rows: rows.filter(row => row.kind !== 'swatches')}, ...rows.filter(row => row.kind === 'swatches').flatMap(row => [{kind: 'meta', text: row.caption}, row])] : [])]}];
}

/** One look choice as a field: a switch (a toggle), a select (a list) or a row of swatches (a colour). */
function lookRow(source, choice) {
  const value = lookValue(source, choice), data = {'box-look': choice.id};
  const optionName = option => option.name ?? String(option.value);
  if (choice.kind === 'toggle') return {kind: 'field-switch', id: `box-look-${choice.id}`, label: choice.name, checked: Number(value) === 1, data, span: 2};
  if (choice.kind === 'colour') return {kind: 'swatches', label: choice.name, caption: choice.name, items: choice.options.map(option => ({value: option.color ?? String(option.value), tip: optionName(option),
    label: optionName(option), pressed: String(option.value) === String(value), data: {...data, 'box-look-value': String(option.value)}}))};
  return {kind: 'select', id: `box-look-${choice.id}`, label: choice.name, span: 2, value: String(value), data,
    options: choice.options.map(option => ({value: String(option.value), label: optionName(option)}))};
}

// ---- wiring

/**
 * Wires the sections on the inspector `app.inspector`: the dials (drag, notches, keys: one history step a gesture), Tilt,
 * the views, looks, the skin and the pack. `app` is what characters.mjs hands over.
 */
export function installBoxSections(app) {
  const {editor, inspector: root} = app;
  requestRefresh = () => app.queueUI();
  const guard = app.guarded;
  let dialGesture = false;

  const run = (operation, {refresh = true} = {}) => {
    try { operation(); } catch (error) { app.fail(error); }
    if (refresh) { app.queueUI(); app.requestRender(); }
  };
  const target = () => {
    const pose = boxPose(editor);
    return pose ? turnTargetOf(editor, pose, editor.figure?.segments?.[editor.selectedJoint]?.segment_id) : null;
  };

  // The dial: a press or a key turns to a notch; a drag is one gesture.
  const paint = (element, extra = {}) => {
    const key = element.dataset.picture, picture = key ? keptPicture(key) : null;
    paintDial(element, {picture, ...extra});
    if (key && !picture) requestPicture(element, key);
  };
  function requestPicture(element, key) {
    const definition = selectedDefinition(editor), object = editor.object;
    if (!definition || !object) return;
    const segment = element.dataset.segment ? Number(element.dataset.segment) : null;
    void boxPicture(key, () => poseDocument(definition, object, {segment}), {size: DIAL_PICTURE}).then(bitmap => {
      if (bitmap && element.isConnected && element.dataset.picture === key) paintDial(element, {picture: bitmap});
    });
  }
  const stepTo = (element, index) => {
    const steps = Number(element.dataset.steps) || 8, degrees = viewDegrees(index, steps);
    if (element.dataset.turns === 'facing') editor.setBoxFacing({facing: degrees});
    else editor.setBoxPart({segment: Number(element.dataset.segment), turn: degrees});
  };
  installDials(root, {guard, paint,
    onBegin: () => { app.pause(); app.finishEdit(); dialGesture = editor.beginDrag('Turn'); },
    onStep: (element, index, {gesture}) => run(() => {
      if (!gesture) { app.pause(); app.finishEdit(); }
      stepTo(element, index);
    }),
    onEnd: (element, commit) => run(() => { if (dialGesture && editor.dragging) commit ? editor.commitDrag() : editor.cancelDrag(); dialGesture = false; }),
  });

  // Each dial is painted when it appears and whenever what it shows changes; the inspector only rewrites its attributes.
  const painted = new WeakMap();
  // A dial made while its panel was hidden has no size yet: it is painted when it gets one.
  const sized = new ResizeObserver(() => sync());
  const sync = () => {
    for (const element of root.querySelectorAll('[data-box-dial]')) {
      if (!painted.has(element)) sized.observe(element);
      const state = `${element.dataset.index}|${element.dataset.steps}|${element.dataset.picture}|${element.clientWidth}`;
      if (painted.get(element) === state) continue;
      painted.set(element, state);
      paint(element);
    }
  };
  let frame = 0;
  new MutationObserver(() => { if (!frame) frame = requestAnimationFrame(() => { frame = 0; sync(); }); })
    .observe(root, {subtree: true, childList: true, attributes: true, attributeFilter: ['data-index', 'data-steps', 'data-picture']});
  app.onThemeChange?.(() => { for (const element of root.querySelectorAll('[data-box-dial]')) { painted.delete(element); } sync(); });

  // A step either way, and Tilt's steps: the selection's (one history step each).
  const step = (options) => run(() => { const t = target(); if (t) { app.pause(); app.finishEdit(); editor.stepBoxTurn(options(t)); } });
  app.actions['box-turn-left'] = () => step(t => t.whole ? {turn: -1} : {segment: t.part.segment, turn: -1});
  app.actions['box-turn-right'] = () => step(t => t.whole ? {turn: 1} : {segment: t.part.segment, turn: 1});
  app.actions['box-tilt-down'] = () => step(t => t.part ? {segment: t.part.segment, tilt: -1} : {tilt: 0});
  app.actions['box-tilt-up'] = () => step(t => t.part ? {segment: t.part.segment, tilt: 1} : {tilt: 0});

  // Tilt typed in degrees, and its label dragged sideways a step every 24 px, as the stage's D-drag does.
  root.addEventListener('change', guard(event => {
    const input = event.target.closest?.('input[data-property="box_tilt"]');
    if (input) {
      const t = target(), value = Number(input.value);
      if (t?.part && Number.isFinite(value)) run(() => { app.finishEdit(); editor.setBoxPart({segment: t.part.segment, tilt: value}); });
      return;
    }
    const look = event.target.closest?.('[data-box-look]');
    if (look && (look.tagName === 'SELECT' || look.type === 'checkbox')) void changeLook(look.dataset.boxLook, look.type === 'checkbox' ? (look.checked ? 1 : 0) : look.value);
  }));
  let scrub = null;
  root.addEventListener('pointerdown', guard(event => {
    const label = event.target.closest?.('[data-property-row="box_tilt"] [data-property-scrub]');
    const t = label && event.button === 0 && target();
    if (!t?.part) return;
    event.preventDefault();
    app.pause(); app.finishEdit();
    if (!editor.beginDrag('Tilt')) return;
    label.setPointerCapture(event.pointerId);
    scrub = {label, pointer: event.pointerId, segment: t.part.segment, applied: 0, tracker: createTurnTracker({x: event.clientX, y: event.clientY, time: event.timeStamp, axes: 'x'})};
  }));
  root.addEventListener('pointermove', guard(event => {
    if (!scrub || event.pointerId !== scrub.pointer) return;
    const {steps} = scrub.tracker.move(event.clientX, event.clientY, event.timeStamp);
    if (steps !== scrub.applied) run(() => { editor.stepBoxTurn({segment: scrub.segment, tilt: steps - scrub.applied}); scrub.applied = steps; });
  }));
  const endScrub = guard(event => {
    if (!scrub || event.pointerId !== scrub.pointer) return;
    const ended = scrub; scrub = null;
    run(() => { if (editor.dragging) event.type === 'pointercancel' ? editor.cancelDrag() : editor.commitDrag(); });
    if (ended.label.hasPointerCapture?.(event.pointerId)) ended.label.releasePointerCapture(event.pointerId);
  });
  root.addEventListener('pointerup', endScrub);
  root.addEventListener('pointercancel', endScrub);

  // The views a turn has, looks given by swatches, the skin and the pack.
  root.addEventListener('click', guard(event => {
    const views = event.target.closest?.('[data-box-steps]');
    if (views) { run(() => { app.finishEdit(); editor.setBoxSteps({steps: Number(views.dataset.boxSteps)}); }); return; }
    const swatch = event.target.closest?.('[data-box-look-value]');
    if (swatch) { void changeLook(swatch.dataset.boxLook, swatch.dataset.boxLookValue); return; }
    if (event.target.closest?.('[data-box-replace-skin]')) { void replaceSkin(); return; }
    const arms = event.target.closest?.('[data-box-arms]');
    if (arms) { void changeArms(arms.dataset.boxArms); return; }
    if (event.target.closest?.('[data-box-use-current]')) void useCurrentPack();
  }));

  /** The selected figure's definition and the service's entry for its source. */
  async function sourced() {
    const definition = selectedDefinition(editor), source = definition?._styk.box.source;
    if (!source?.key) return null;
    const service = await gameArt(), entry = (await service.catalogue()).get(source.key);
    return entry ? {definition, source, service, entry} : null;
  }
  /** Gives the figure `made` (a character or an item from the service): its shape and picture, one history step. */
  function reskin(definition, made, said = null) {
    if (editor.object?.figure_type_id !== definition.figure_type_id) return;
    run(() => {
      app.finishEdit();
      editor.replaceBoxModel({figure: definition.figure_type_id, model: made.model, picture: made.picture.bytes, source: made.source});
      if (said) app.say?.({messageKey: said, messageParams: {name: definition.name}});
    });
  }
  async function changeLook(id, raw) {
    try {
      const found = await sourced();
      if (!found || found.entry.kind !== 'mob') return;
      const choice = found.service.looks(found.entry).find(entry => entry.id === id);
      if (!choice) return;
      reskin(found.definition, await found.service.character(found.entry, nextLook(found.source, choice, raw)));
    } catch (error) { app.fail(error); }
  }
  async function useCurrentPack() {
    try {
      const found = await sourced();
      if (!found) return;
      const made = found.entry.kind === 'mob' ? await found.service.character(found.entry, found.source.look ?? {})
        : found.entry.kind === 'ui' ? await found.service.sprite(found.entry) : await found.service.item(found.entry);
      reskin(found.definition, made, 'blocksCharacters.packChanged');
      forgetSources();
    } catch (error) { app.fail(error); }
  }
  async function replaceSkin() {
    const definition = selectedDefinition(editor);
    if (!definition) return;
    try {
      const file = await app.chooseSkinFile();
      if (!file) return;
      const service = await gameArt(), made = await service.playerCharacter(new Uint8Array(await file.arrayBuffer()));
      reskin(definition, made);
    } catch (error) { app.fail(error); }
  }
  async function changeArms(arms) {
    const definition = selectedDefinition(editor);
    if (!definition || slimArms(definition) === (arms === 'slim')) return;
    // The player shapes load with the game art, not at launch.
    try {
      const {playerShape} = await import('../game-art/player-shapes.mjs');
      if (editor.object?.figure_type_id !== definition.figure_type_id) return;
      run(() => { app.finishEdit(); editor.replaceBoxModel({figure: definition.figure_type_id, model: playerShape(arms)}); });
    } catch (error) { app.fail(error); }
  }

  return {
    /** The game art changed or another document opened: what was read of sources and the pictures go. */
    forget() { forgetSources(); forgetPictures(); app.queueUI(); },
    sync,
  };
}

