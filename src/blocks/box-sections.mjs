/**
 * A box figure's sections in Properties (docs/BLOCKS.md, "Box figures" › In the interface; experience.md §5.1):
 *
 * - **Facing** (the figure) and **Pose** (a selected part): the turn dial (box-dial.mjs) with the view's words beside it
 *   and a step either way; for a part everything about it in one place: **Tilt** in the Order stepper's grammar
 *   ("Tilt ↓ 0° ↑") beside its **Angle** (its swing: 0 at rest in every view, `getBoxPose`'s `swing`, written with
 *   `setBoxPart`), its **Position** (how far it is moved from
 *   where it hangs, src/blocks/part-handles.mjs) with **Put back**, and **Reset part** in the title; the views a turn has
 *   (45° │ 22.5°) as a quiet choice. The dial and its words show the view the figure or the part is seen in (box-turn.mjs
 *   `seenView`), and a view chosen there is the view it is then seen in; a part's Tilt is its own, with a note while a part
 *   above it is tilted. The figure's body (its trunk, box-turn.mjs `trunkOf`) turns the whole figure, as a drag on
 *   it does, and the whole figure's Facing has the body's Tilt (its lean) under the dial.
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
import {blockEditGuard, gameArt} from './app-context.mjs';
import {dialMarkup, installDials, paintDial} from './box-dial.mjs';
import {boxPicture, forgetPictures, keptPicture, poseDocument} from './box-pictures.mjs';
import {boxPose, createTurnTracker, degreesText, signedDegrees, stepOptions, turnSetting, turnTargetOf, turnWordsKey, viewText} from './box-turn.mjs';
import {offsetFor, offsetOf, partMovesByBase, partOffsets, positionOf, resetPart, texelOf} from './part-handles.mjs';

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

/**
 * The nearest part above `part` in `pose` that is tilted, or null. A part's Tilt is its own, in its parent's frame: what a tilt
 * above it adds cannot be added to the number once a turn lies between (tilts about different axes do not add), so Pose says
 * whose tilt it rides on instead.
 */
function tiltedAbove(pose, part) {
  const bySegment = new Map(pose.parts.map(entry => [entry.segment, entry]));
  for (let entry = bySegment.get(part.parent), left = pose.parts.length; entry && left > 0; entry = bySegment.get(entry.parent), left--) {
    if (entry.view?.tilt) return entry;
  }
  return null;
}

/** "Head's tilt adds to Body's (tilted up · 45°)", under a part's Tilt while a part above it is tilted; null otherwise. */
function tiltNote(pose, part) {
  const above = part && tiltedAbove(pose, part);
  if (!above) return null;
  const params = {part: part.name, above: above.name, view: viewText(above.view, {tilt: true})};
  return {kind: 'meta', text: interfaceText('blocksCharacters.tiltAddsTo', params), textKey: 'blocksCharacters.tiltAddsTo', textParams: params};
}

/** A pose's picture key: what the dial's middle shows (the figure or one part, in this pose). */
function pictureKey(definition, object, segment) {
  return JSON.stringify([definition.figure_type_id, definition.image_assets?.[0]?.data_url?.length ?? 0, segment ?? 'all', object._stykBox ?? null,
    (object.angles ?? []).map(angle => Math.round(angle * 1000)), object.image_text_flags ?? 0]);
}

/**
 * The core section of the selected box figure for the inspector, Facing (the figure) or Pose (`joint`: a part), first in its
 * context; [] when the selection is not one box figure. `number(label, key, value, unit, extra)` is the inspector's own number
 * row (its precision and animated values); without it a part's Angle and Position are left out.
 */
export function boxSections(editor, {joint = false, number = null} = {}) {
  if (editor.selectedUids?.size !== 1) return [];
  const definition = selectedDefinition(editor);
  if (!definition) return [];
  const pose = boxPose(editor);
  if (!pose) return [];
  const object = editor.object, segment = joint ? editor.figure?.segments?.[editor.selectedJoint]?.segment_id : null;
  const target = turnTargetOf(editor, pose, segment);
  // The dial and the words show the view the figure or the part is seen in (box-turn.mjs `seenView`), as the stage shows it.
  const steps = pose.steps, index = target.view.turn % steps;
  const stepButton = direction => ({action: direction < 0 ? 'box-turn-left' : 'box-turn-right', icon: direction < 0 ? 'chevron-left' : 'chevron-right', tabindex: -1,
    label: interfaceText(direction < 0 ? 'blocksCharacters.turnLeft' : 'blocksCharacters.turnRight'), labelKey: direction < 0 ? 'blocksCharacters.turnLeft' : 'blocksCharacters.turnRight'});
  const name = target.whole ? interfaceText('blocksCharacters.facing') : interfaceText('blocksCharacters.turnOf', {name: target.part.name});
  const dial = dialMarkup({id: 'box-dial', name, index, steps, owned: 'box-dial', tip: {text: interfaceText('blocksCharacters.dialTip'), key: 'blocksCharacters.dialTip'}, data: {
    turns: target.whole ? 'facing' : 'part', ...(target.whole ? {} : {segment: target.part.segment}), picture: pictureKey(definition, object, target.whole ? null : target.part.segment)}});
  // Tilt tilts the part, or for the whole figure its body (a lean, as Shift+Q and Shift+E and a D-drag up over it do).
  const tilt = target.tiltPart && {kind: 'stepper-field', key: 'box_tilt', label: interfaceText('blocksCharacters.tilt'), labelKey: 'blocksCharacters.tilt', unit: '°',
    value: signedDegrees(target.tiltView.tiltDegrees), precision: 1,
    groupLabel: interfaceText('blocksCharacters.tiltOf', {name: target.tiltPart.name}), tip: interfaceText('blocksCharacters.tiltTip'), tipKey: 'blocksCharacters.tiltTip',
    data: {'box-segment': target.tiltPart.segment},
    down: {action: 'box-tilt-down', icon: 'step-down', label: interfaceText('blocksCharacters.tiltDown'), labelKey: 'blocksCharacters.tiltDown'},
    up: {action: 'box-tilt-up', icon: 'step-up', label: interfaceText('blocksCharacters.tiltUp'), labelKey: 'blocksCharacters.tiltUp'}};
  const views = {kind: 'segmented', mode: 'pressed', label: interfaceText('blocksCharacters.views'), labelKey: 'blocksCharacters.views', inline: Boolean(tilt), value: steps,
    description: interfaceText('blocksCharacters.viewsDescription'), descriptionKey: 'blocksCharacters.viewsDescription',
    options: [8, 16].map(count => ({value: count, label: interfaceText(count === 8 ? 'blocksCharacters.views8' : 'blocksCharacters.views16'), labelKey: count === 8 ? 'blocksCharacters.views8' : 'blocksCharacters.views16',
      tip: interfaceText(count === 8 ? 'blocksCharacters.views8Tip' : 'blocksCharacters.views16Tip'), tipKey: count === 8 ? 'blocksCharacters.views8Tip' : 'blocksCharacters.views16Tip', data: {'box-steps': count}}))};
  const control = {kind: 'markup', html: `<div class="box-turn" data-section="box-turn-control">${dial}${turnSide(target.view, {stepLeft: stepButton(-1), stepRight: stepButton(1)})}</div>`};
  // The figure faces; a part, its body too (whose turn turns the figure, as a drag on it does), has its whole pose here.
  if (!target.part) return [{id: 'box-turn', title: interfaceText('blocksCharacters.facing'), titleKey: 'blocksCharacters.facing', rows: [control, ...(tilt ? [{kind: 'grid', rows: [tilt]}] : []), {...views, inline: false}]}];
  return [{id: 'box-turn', title: interfaceText('blocksCharacters.pose'), titleKey: 'blocksCharacters.pose',
    actions: partOffsets(editor) ? [{action: 'box-part-reset', icon: 'reset', label: interfaceText('blocksCharacters.part.reset'), labelKey: 'blocksCharacters.part.reset',
      tip: interfaceText('blocksCharacters.part.resetTip', {name: target.part.name}), tipKey: 'blocksCharacters.part.resetTip', tipParams: {name: target.part.name}}] : [],
    rows: [control, {kind: 'grid', rows: [tilt, number && partAngle(target.part, number)].filter(Boolean)}, ...[tiltNote(pose, target.tiltPart)].filter(Boolean), ...partPosition(editor, definition, pose, target.part, number), {...views, inline: false}]}];
}

/**
 * A part's Angle: its swing in the picture, 0 at rest in whatever view it is seen in (`getBoxPose`'s `swing`, degrees as the app's
 * angles turn), not the joint's stored angle, which also holds the direction its bone is drawn in at rest. Typed or dragged, it is
 * written as a swing (`setBoxPart`, installBoxSections).
 */
function partAngle(part, number) {
  return number(interfaceText('inspectorView.angle'), 'box_swing', part.swing ?? 0, '°', {field: false, labelKey: 'inspectorView.angle', labelParams: {},
    description: interfaceText('blocksCharacters.part.angleDescription'), descriptionKey: 'blocksCharacters.part.angleDescription'});
}

/** A part's Position (how far it is moved from where it hangs) with Put back, when the engine moves parts and the part moves by a
 * base of its own (not the trunk, which the figure's origin moves). */
function partPosition(editor, definition, pose, part, number) {
  if (!number || !partOffsets(editor) || !partMovesByBase(definition, part.segment)) return [];
  const entry = pose.parts.find(candidate => candidate.segment === part.segment), at = positionOf(entry, texelOf(editor, definition));
  const moved = offsetOf(entry).some(value => value !== 0);
  const field = (axis, value) => number(axis, `box_offset_${axis.toLowerCase()}`, value, 'px', {field: false,
    description: interfaceText(`blocksCharacters.part.position${axis}`), descriptionKey: `blocksCharacters.part.position${axis}`});
  const putBack = renderButton({action: 'box-part-put-back', icon: 'reset', text: true, size: 'sm', disabled: !moved,
    label: interfaceText('blocksCharacters.part.resetPosition'), labelKey: 'blocksCharacters.part.resetPosition',
    tip: interfaceText('blocksCharacters.part.resetPositionTip'), tipKey: 'blocksCharacters.part.resetPositionTip'}, {t: interfaceText}, {size: 'sm'});
  return [{kind: 'markup', html: `<div class="ui-row box-position-row"><span class="ui-row-label" data-i18n="blocksCharacters.part.position">${escapeHTML(interfaceText('blocksCharacters.part.position'))}</span>${putBack}</div>`},
    {kind: 'grid', rows: [field('X', at.x), field('Y', at.y)]}];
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
  // A view chosen on the dial is the view it is then seen in: a part's stored turn is that view less what its parent shows.
  const stepTo = index => {
    const t = target();
    if (!t) return;
    if (t.whole) editor.setBoxFacing(turnSetting(t, index));
    else editor.setBoxPart(turnSetting(t, index));
  };
  installDials(root, {guard, paint,
    onBegin: () => { app.pause(); app.finishEdit(); dialGesture = editor.beginDrag('Turn'); },
    onStep: (element, index, {gesture}) => run(() => {
      if (!gesture) { app.pause(); app.finishEdit(); }
      stepTo(index);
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
  const step = (direction, tilt = false) => run(() => {
    const t = target(), options = t && stepOptions(t, direction, tilt);
    if (options) { app.pause(); app.finishEdit(); editor.stepBoxTurn(options); }
  });
  const {actions} = app;
  Object.assign(actions, {
    'box-turn-left': () => step(-1),
    'box-turn-right': () => step(1),
    'box-tilt-down': () => step(-1, true),
    'box-tilt-up': () => step(1, true),
    // Put the part back where it hangs, or reset its whole pose, each in one history step.
    'box-part-put-back': () => run(() => { app.pause(); app.finishEdit(); resetPart(editor, 'offset'); }),
    'box-part-reset': () => run(() => { app.pause(); app.finishEdit(); resetPart(editor, 'all'); }),
  });

  /**
   * The selected part's field `input` is (its Angle, or Position's X or Y), as what a drag of it is called, its value now and how to
   * set it (one session call: one history step, or a step of the gesture open); null for another field or when it cannot be set.
   */
  const partField = input => {
    const key = input?.dataset?.property ?? '', t = target(), definition = selectedDefinition(editor);
    if (!t?.part || !definition) return null;
    if (key === 'box_swing') return {label: 'Swing part', value: t.part.swing ?? 0, set: value => editor.setBoxPart({segment: t.part.segment, swing: value})};
    const axis = /^box_offset_([xy])$/.exec(key)?.[1];
    if (!axis || !partOffsets(editor)) return null;
    const k = texelOf(editor, definition), now = positionOf(t.pose.parts.find(part => part.segment === t.part.segment), k);
    return {label: 'Move part', value: now[axis], set: value => partOffsets(editor)?.set(editor.selectedUid, t.part.segment, offsetFor(axis === 'x' ? value : now.x, axis === 'y' ? value : now.y, k))};
  };

  // Tilt typed in degrees, and its label dragged sideways a step every 24 px, as the stage's D-drag does.
  root.addEventListener('change', guard(event => {
    const input = event.target.closest?.('input[data-property="box_tilt"]');
    if (input) {
      const t = target(), value = Number(input.value);
      if (t?.tiltPart && Number.isFinite(value)) run(() => { app.finishEdit(); editor.setBoxPart({segment: t.tiltPart.segment, tilt: value}); });
      return;
    }
    const field = partField(event.target.closest?.('input[data-property]'));
    if (field) {
      const value = Number(event.target.value);
      if (Number.isFinite(value)) run(() => { app.finishEdit(); field.set(value); });
      return;
    }
    const look = event.target.closest?.('[data-box-look]');
    if (look && (look.tagName === 'SELECT' || look.type === 'checkbox')) void changeLook(look.dataset.boxLook, look.type === 'checkbox' ? (look.checked ? 1 : 0) : look.value);
  }));
  let scrub = null;
  let slide = null;
  // A part's Angle and Position dragged by their labels: one gesture, a degree or a pixel a pixel of pointer (Shift a tenth).
  // The click a drag ends with would land on the field's label, which puts the keys in the field (so Ctrl+Z would not undo the
  // drag): it is swallowed, as the inspector's own drags do (property-controls.mjs).
  let swallowClick = false;
  root.addEventListener('pointerdown', guard(event => {
    const handle = event.target.closest?.('[data-property-scrub]'), field = handle && event.button === 0 && partField(handle.closest('.ui-field')?.querySelector('input[data-property]'));
    if (!field) return;
    event.preventDefault(); event.stopPropagation();
    swallowClick = false;
    app.pause(); app.finishEdit();
    if (!editor.beginDrag(field.label)) return;
    handle.setPointerCapture(event.pointerId);
    slide = {handle, pointer: event.pointerId, field, start: field.value, x: event.clientX};
  }), {capture: true});
  root.addEventListener('pointermove', guard(event => {
    if (!slide || event.pointerId !== slide.pointer) return;
    const scale = event.shiftKey ? .1 : 1, value = slide.start + (event.clientX - slide.x) * scale;
    run(() => { slide.field.set(value); });
  }));
  const endSlide = guard(event => {
    if (!slide || event.pointerId !== slide.pointer) return;
    const ended = slide; slide = null;
    swallowClick = event.type === 'pointerup';
    run(() => { if (editor.dragging) event.type === 'pointercancel' ? editor.cancelDrag() : editor.commitDrag(); });
    if (ended.handle.hasPointerCapture?.(event.pointerId)) ended.handle.releasePointerCapture(event.pointerId);
  });
  root.addEventListener('pointerup', endSlide);
  root.addEventListener('pointercancel', endSlide);
  root.addEventListener('click', event => {
    if (!swallowClick) return;
    swallowClick = false;
    if (event.detail !== 0) { event.preventDefault(); event.stopPropagation(); }
  }, {capture: true});
  root.addEventListener('pointerdown', guard(event => {
    const label = event.target.closest?.('[data-property-row="box_tilt"] [data-property-scrub]');
    const t = label && event.button === 0 && target();
    if (!t?.tiltPart) return;
    event.preventDefault();
    app.pause(); app.finishEdit();
    if (!editor.beginDrag('Tilt')) return;
    label.setPointerCapture(event.pointerId);
    scrub = {label, pointer: event.pointerId, segment: t.tiltPart.segment, applied: 0, tracker: createTurnTracker({x: event.clientX, y: event.clientY, time: event.timeStamp, axes: 'x'})};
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
    const current = blockEditGuard(editor, {unchanged: true});
    const definition = selectedDefinition(editor), source = definition?._styk.box.source;
    if (!source?.key) return null;
    const service = await gameArt(), entry = (await service.catalogue()).get(source.key);
    return entry && current() ? {definition, source, service, entry, current} : null;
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
      const made = await found.service.character(found.entry, nextLook(found.source, choice, raw));
      if (found.current()) reskin(found.definition, made);
    } catch (error) { app.fail(error); }
  }
  async function useCurrentPack() {
    try {
      const found = await sourced();
      if (!found) return;
      const made = found.entry.kind === 'mob' ? await found.service.character(found.entry, found.source.look ?? {})
        : found.entry.kind === 'ui' ? await found.service.sprite(found.entry) : await found.service.item(found.entry);
      if (!found.current()) return;
      reskin(found.definition, made, 'blocksCharacters.packChanged');
      forgetSources();
    } catch (error) { app.fail(error); }
  }
  async function replaceSkin() {
    const definition = selectedDefinition(editor), current = blockEditGuard(editor, {unchanged: true});
    if (!definition) return;
    try {
      const file = await app.chooseSkinFile();
      if (!file) return;
      const service = await gameArt(), made = await service.playerCharacter(new Uint8Array(await file.arrayBuffer()));
      if (current()) reskin(definition, made);
    } catch (error) { app.fail(error); }
  }
  async function changeArms(arms) {
    const definition = selectedDefinition(editor), current = blockEditGuard(editor, {unchanged: true});
    if (!definition || slimArms(definition) === (arms === 'slim')) return;
    // The player shapes load with the game art, not at launch.
    try {
      const {playerShape} = await import('../game-art/player-shapes.mjs');
      if (!current() || editor.object?.figure_type_id !== definition.figure_type_id) return;
      run(() => { app.finishEdit(); editor.replaceBoxModel({figure: definition.figure_type_id, model: playerShape(arms)}); });
    } catch (error) { app.fail(error); }
  }

  return {
    /** The game art changed or another document opened: what was read of sources and the pictures go. */
    forget() { forgetSources(); forgetPictures(); app.queueUI(); },
    sync,
  };
}

