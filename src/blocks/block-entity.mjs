/** One selected block figure. Breakage is an ordinary pose value, not an effects clip.
 * Only the next action's preferred length is view state: the actual timing is two draggable keys. */
import {t} from '../localization.mjs';
import {escapeHTML, renderButton} from '../inspector-kit.mjs';
import {UserActionError} from '../user-action-error.mjs';
import {messageError} from '../localized-error.mjs';

const duration = new WeakMap();
const label = key => `<span data-i18n="${key}">${escapeHTML(t(key))}</span>`;
const button = (action, key, disabled, variant) => renderButton({
  text: true, size: 'sm', label: t(key), labelKey: key, data: {'entity-action': action}, disabled, variant,
}, {t});

export function blockEntitySections(editor) {
  if (editor.selectedUids?.size !== 1 || editor.figure?._styk?.blockEntity?.version !== 1) return [];
  const object = editor.object, pose = object?._stykBlock;
  if (pose?.version !== 1) return [];
  const locked = Boolean(editor.getLayer?.(editor.layerForUid(object.unique_id))?.locked);
  const slider = (field, key, min, max, value, disabled = false) => `<label class="block-entity-slider">${label(key)}
      <output>${Math.round(value)}%</output><input type="range" class="motion-slider" min="${min}" max="${max}" step="1"
        aria-label="${escapeHTML(t(key))}" data-i18n-aria-label="${key}" value="${Math.round(value)}" data-entity-field="${field}"${locked || disabled ? ' disabled' : ''}></label>`;
  const toggle = (field, key, disabled = false) => `<label class="block-entity-toggle"><input type="checkbox" data-entity-field="${field}"${pose[field] ? ' checked' : ''}${locked || disabled ? ' disabled' : ''}>${label(key)}</label>`;
  return [{id: 'block-entity', place: 'titled', open: true, title: t('blocksWorld.entity'), titleKey: 'blocksWorld.entity',
    rows: [
      {kind: 'markup', controls: 4, html: `<div class="block-entity-controls" data-entity-uid="${Number(object.unique_id)}">
        ${slider('progress', 'blocksWorld.breakage', 0, 100, pose.progress)}
        <label class="block-entity-duration">${label('blocksWorld.breakLength')}
          <input type="number" min="1" max="600" step="1" data-entity-length value="${duration.get(editor) ?? 12}"${locked ? ' disabled' : ''}></label>
        <div class="block-entity-actions">${button('break', 'blocksWorld.animateBreak', locked, 'primary')}${button('restore', 'blocksWorld.restore', locked || pose.progress === 0, 'ghost')}</div>
      </div>`},
      {kind: 'meta', text: t('blocksWorld.breakHint'), textKey: 'blocksWorld.breakHint'},
      {kind: 'markup', controls: 4, html: `<div class="block-entity-controls" data-entity-uid="${Number(object.unique_id)}">
        <div class="block-entity-switches">${toggle('drop', 'blocksWorld.drop')}${toggle('bob', 'blocksWorld.bob', !pose.drop)}</div>
        ${slider('size', 'blocksWorld.dropSize', 10, 100, pose.size * 100, !pose.drop)}
        ${slider('hover', 'blocksWorld.dropLift', 0, 200, pose.hover * 100, !pose.drop)}
      </div>`},
    ]}];
}

export function installBlockEntities(app) {
  const {editor, inspector: root} = app;
  let gesture = null;
  const current = el => el && Number(el.closest('[data-entity-uid]')?.dataset.entityUid) === editor.selectedUid;
  const refresh = () => { app.requestRender(); app.queueUI(); };
  const report = error => app.fail(/^errors\.blocks\./.test(error.messageKey ?? '')
    ? messageError(new UserActionError(error.message), error.messageKey, error.messageParams ?? {}) : error);
  const prepare = () => { app.pause(); app.finishEdit(); };
  const commit = (event, cancel = false) => {
    if (!gesture || (event.pointerId != null && gesture.id !== event.pointerId)) return;
    const {input} = gesture; gesture = null;
    try {
      if (editor.dragging) cancel || !current(input) ? editor.cancelDrag() : editor.commitDrag();
    } catch (error) { report(error); }
    refresh();
  };
  root.addEventListener('pointerdown', app.guarded(event => {
    const input = event.target.closest?.('input[type="range"][data-entity-field]');
    if (!current(input) || gesture || event.button !== 0 || input.disabled) return;
    prepare();
    if (editor.beginDrag('Edit block entity')) gesture = {id: event.pointerId, input};
  }), true);
  // Listen at the window too: a release outside the panel still completes exactly one edit.
  window.addEventListener('pointerup', event => commit(event), true);
  window.addEventListener('pointercancel', event => commit(event, true), true);
  window.addEventListener('blur', event => commit(event, true));
  window.addEventListener('keydown', event => {
    if (gesture && event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); commit(event, true); }
  }, true);
  root.addEventListener('input', app.guarded(event => {
    const input = event.target.closest?.('input[type="range"][data-entity-field]');
    if (!current(input)) return;
    const field = input.dataset.entityField;
    if (!gesture) prepare();
    const value = input.valueAsNumber;
    input.parentElement.querySelector('output').textContent = Math.round(value) + '%';
    try {
      editor.setBlockEntity({[field]: field === 'progress' ? value : value / 100});
      app.requestRender();
      if (!gesture) app.queueUI();
    } catch (error) { commit(event, true); report(error); }
  }));
  root.addEventListener('change', app.guarded(event => {
    const input = event.target;
    if (!current(input)) return;
    if (input.matches('[data-entity-length]')) {
      const n = Math.min(600, Math.max(1, Math.round(input.valueAsNumber) || 12));
      duration.set(editor, n); input.value = String(n);
    } else if (input.matches('input[type="checkbox"][data-entity-field]')) {
      prepare(); editor.setBlockEntity({[input.dataset.entityField]: input.checked}); refresh();
    }
  }));
  root.addEventListener('click', app.guarded(event => {
    const clicked = event.target.closest?.('[data-entity-action]');
    if (!current(clicked)) return;
    prepare();
    try {
      if (clicked.dataset.entityAction === 'break') editor.animateBlockBreak({length: duration.get(editor) ?? 12});
      else editor.setBlockEntity({progress: 0});
    } catch (error) { report(error); }
    refresh();
  }));
}
