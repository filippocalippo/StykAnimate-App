/**
 * The turn dial of a box figure (docs/BLOCKS.md, "Box figures" › In the interface): a ring seen from above with a notch per
 * view (8, or 16 at 22.5°), the viewer at the bottom, so the notch at the bottom is the front and a figure turned to the
 * viewer's right has its mark on the right; the current view of the figure or of a part, drawn by the engine, in its middle.
 *
 * One element and one tab stop: a `role=slider` whose value is the view, with a value text a screen reader says well
 * ("Turned right, 45°"). A press on a notch chooses it, a drag around the ring turns through the notches, the arrow keys
 * step (Home: the front), and everything is drawn on one canvas that is painted in place: nothing is inserted while a
 * person turns it. The markup comes from `dialMarkup` (the inspector rebuilds it as its sections update, and keeps the
 * canvas, which it owns); `paintDial` draws it from the element's attributes and the picture it was given.
 */
import {escapeHTML} from '../inspector-kit.mjs';
import {t as interfaceText} from '../localization.mjs';
import {messageAttributes} from '../localization-bindings.mjs';
import {degreesText, signedDegrees, turnWordsKey} from './box-turn.mjs';

/** The view's index (0 at the front, counting toward the viewer's right) as degrees in (-180, 180]. */
export const viewDegrees = (index, steps) => signedDegrees(index * 360 / steps);
/** The index of `degrees` among `steps` views (the nearest, a half away from zero, as the engine rounds). */
export function viewIndex(degrees, steps) {
  const step = 360 / steps, n = Math.sign(degrees) * Math.round(Math.abs(degrees) / step);
  return ((n % steps) + steps) % steps;
}
/** "Turned right, 45°": what the slider says of a view. */
export const dialValueText = (index, steps) => {
  const degrees = viewDegrees(index, steps);
  return interfaceText('blocksCharacters.dialValue', {view: {messageKey: turnWordsKey(degrees, 'viewLabel')}, degrees: degreesText(degrees)});
};

/**
 * The dial's markup: `{id, name, index, steps, disabled, size, owned, tip}`. `name` is what it turns ("Facing", "Turn"); `owned`
 * marks its canvas as the caller's (the inspector keeps such a node as it is), its value the key the inspector knows it by; `tip`
 * (`{text, key}`) is its tooltip, how it is used.
 */
export function dialMarkup({id, name, nameKey, index, steps, disabled = false, owned = null, size = 'md', data = {}, tip = null}) {
  const degrees = viewDegrees(index, steps);
  const extra = Object.entries(data).map(([key, value]) => ` data-${key}="${escapeHTML(value)}"`).join('');
  return `<div class="box-dial" data-size="${size}" role="slider" tabindex="${disabled ? -1 : 0}" id="${escapeHTML(id)}" aria-label="${escapeHTML(name)}"${nameKey ? ` data-i18n-aria-label="${escapeHTML(nameKey)}"` : ''}`
    + ` aria-valuemin="0" aria-valuemax="${steps - 1}" aria-valuenow="${index}" aria-valuetext="${escapeHTML(dialValueText(index, steps))}" aria-disabled="${disabled}"`
    + (tip ? ` data-tooltip="${escapeHTML(tip.text)}"${tip.key ? ` ${messageAttributes(tip.key, {}, 'data-tooltip')}` : ''}` : '')
    + ` data-box-dial data-index="${index}" data-steps="${steps}" data-degrees="${degrees}"${extra}>`
    + `<canvas class="box-dial-canvas" aria-hidden="true"${owned ? ` data-inspector-owned="${escapeHTML(owned)}"` : ''}></canvas></div>`;
}

/** The view a point (client coordinates) on the dial `element` points at, or null near its middle (the picture). */
export function dialIndexAt(element, clientX, clientY, steps, {anywhere = false} = {}) {
  const rect = element.getBoundingClientRect(), cx = rect.left + rect.width / 2, cy = rect.top + rect.height / 2;
  const dx = clientX - cx, dy = clientY - cy, r = Math.hypot(dx, dy);
  if (!anywhere && r < rect.width * 0.18) return null;
  // The bottom is the front; the right is a turn to the viewer's right (positive).
  const degrees = Math.atan2(dx, dy) * 180 / Math.PI;
  return viewIndex(degrees, steps);
}

const colours = new WeakMap();
/** The dial's colours, resolved by the stylesheet (both themes), read once per theme. */
function palette(element) {
  const style = getComputedStyle(element), theme = document.documentElement.dataset.theme ?? '';
  const known = colours.get(element);
  if (known?.theme === theme) return known;
  const value = {theme, notch: style.color, mark: style.accentColor, ring: style.borderTopColor, well: style.caretColor, hover: style.textDecorationColor};
  colours.set(element, value);
  return value;
}

/**
 * Paints the dial `element` (its canvas) from its attributes: the ring, a notch per view, the current view's mark, `hover`
 * (an index the pointer is over) and `picture` (an ImageBitmap of the view, drawn in the middle at a whole number of device
 * pixels per pixel of the picture where it fits).
 */
export function paintDial(element, {picture = null, hover = null, pending = null} = {}) {
  const canvas = element.querySelector('canvas');
  if (!canvas) return;
  const ratio = globalThis.devicePixelRatio || 1, size = element.clientWidth;
  if (!size) return;
  const pixels = Math.round(size * ratio);
  if (canvas.width !== pixels || canvas.height !== pixels) { canvas.width = pixels; canvas.height = pixels; }
  const context = canvas.getContext('2d');
  const steps = Number(element.dataset.steps) || 8, index = pending ?? (Number(element.dataset.index) || 0);
  const disabled = element.getAttribute('aria-disabled') === 'true';
  const {notch, mark, ring, well, hover: hoverColour} = palette(element);
  context.setTransform(ratio, 0, 0, ratio, 0, 0);
  context.clearRect(0, 0, size, size);
  const c = size / 2, radius = c - 6, inner = radius - 9;
  // The well the view sits in, then the ring of notches around it.
  context.fillStyle = well;
  context.beginPath(); context.arc(c, c, inner, 0, Math.PI * 2); context.fill();
  context.strokeStyle = ring; context.lineWidth = 1;
  context.beginPath(); context.arc(c, c, radius, 0, Math.PI * 2); context.stroke();
  const at = n => { const a = (n * 2 * Math.PI) / steps; return [c + radius * Math.sin(a), c + radius * Math.cos(a)]; };
  for (let n = 0; n < steps; n++) {
    const [x, y] = at(n), major = n % (steps / 4) === 0;
    context.fillStyle = n === hover ? hoverColour : notch;
    context.beginPath(); context.arc(x, y, n === hover ? 3 : major ? 2.25 : 1.5, 0, Math.PI * 2); context.fill();
  }
  if (picture) {
    const room = inner * 2 - 8, fit = Math.min(room / picture.width, room / picture.height);
    // A whole number of device pixels per pixel of the picture keeps its texels square and sharp.
    const scale = fit * ratio >= 1 ? Math.floor(fit * ratio) / ratio : fit;
    const w = picture.width * scale, h = picture.height * scale;
    context.imageSmoothingEnabled = false;
    context.save(); context.beginPath(); context.arc(c, c, inner, 0, Math.PI * 2); context.clip();
    context.drawImage(picture, Math.round((c - w / 2) * ratio) / ratio, Math.round((c - h / 2) * ratio) / ratio, w, h);
    context.restore();
  }
  // The mark of the view on show: where the front points, seen from above.
  const [x, y] = at(index);
  context.globalAlpha = disabled ? 0.45 : 1;
  context.fillStyle = mark;
  context.beginPath(); context.arc(x, y, 5, 0, Math.PI * 2); context.fill();
  context.strokeStyle = well; context.lineWidth = 2;
  context.beginPath(); context.arc(x, y, 5, 0, Math.PI * 2); context.stroke();
  context.globalAlpha = 1;
}

/**
 * Makes `element` (a dial's markup) turn: `onStep(index, {gesture})` for each view chosen, `onBegin()` when a press or a key
 * hold starts one gesture and `onEnd(commit)` when it ends. Delegated on `root`, so the inspector may rebuild the dial's
 * attributes freely. `paint(element, extra)` redraws one (the owner's, which knows the picture). Answers a function that
 * removes the listeners.
 */
export function installDials(root, {onBegin, onStep, onEnd, paint, guard = fn => fn}) {
  let drag = null;
  const dialOf = target => target?.closest?.('[data-box-dial]');
  const usable = element => element && element.getAttribute('aria-disabled') !== 'true';
  const steps = element => Number(element.dataset.steps) || 8;
  const current = element => Number(element.dataset.index) || 0;
  const down = guard(event => {
    const element = dialOf(event.target);
    if (!usable(element) || event.button !== 0 || !event.isPrimary) return;
    event.preventDefault();
    element.focus({preventScroll: true});
    const index = dialIndexAt(element, event.clientX, event.clientY, steps(element));
    drag = {element, pointer: event.pointerId, index: current(element), began: false};
    element.setPointerCapture(event.pointerId);
    if (index !== null) choose(index);
  });
  function choose(index) {
    if (!drag || index === drag.index) return;
    if (!drag.began) { drag.began = true; onBegin(drag.element); }
    drag.index = index;
    paint(drag.element, {pending: index});
    onStep(drag.element, index, {gesture: true});
  }
  const move = guard(event => {
    const element = dialOf(event.target);
    if (drag && event.pointerId === drag.pointer) {
      choose(dialIndexAt(drag.element, event.clientX, event.clientY, steps(drag.element), {anywhere: true}));
      return;
    }
    if (usable(element) && event.pointerType !== 'touch') paint(element, {hover: dialIndexAt(element, event.clientX, event.clientY, steps(element))});
  });
  const up = guard(event => {
    if (!drag || event.pointerId !== drag.pointer) return;
    const ended = drag;
    drag = null;
    if (ended.element.hasPointerCapture?.(event.pointerId)) ended.element.releasePointerCapture(event.pointerId);
    if (ended.began) onEnd(ended.element, event.type !== 'pointercancel');
  });
  const leave = guard(event => { const element = dialOf(event.target); if (element && !drag) paint(element, {}); });
  const key = guard(event => {
    const element = dialOf(event.target);
    if (!usable(element) || event.target !== element) return;
    const n = steps(element), at = current(element);
    const moves = {ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: n / 4, PageDown: -n / 4};
    let index = null;
    if (event.key in moves) index = (at + moves[event.key] + n) % n;
    else if (event.key === 'Home') index = 0;
    else if (event.key === 'End') index = n / 2;
    else return;
    event.preventDefault(); event.stopPropagation();
    if (index !== at) onStep(element, index, {gesture: false});
  });
  root.addEventListener('pointerdown', down);
  root.addEventListener('pointermove', move);
  root.addEventListener('pointerup', up);
  root.addEventListener('pointercancel', up);
  root.addEventListener('pointerout', leave);
  root.addEventListener('keydown', key);
  return () => {
    root.removeEventListener('pointerdown', down); root.removeEventListener('pointermove', move);
    root.removeEventListener('pointerup', up); root.removeEventListener('pointercancel', up);
    root.removeEventListener('pointerout', leave); root.removeEventListener('keydown', key);
  };
}
