/**
 * Turning a box figure on the stage and by keys (docs/BLOCKS.md, "Box figures" › In the interface): hold the depth key (D)
 * and drag sideways over a part to turn it a view at a time, up or down to tilt it; over the figure's body or its origin the
 * drag turns the whole figure. Q and E turn the selection a view, with Shift they tilt; a held key repeats a few views a
 * second and the whole hold is one history step, as a drag is. While D is held, or a turn is under way, the stage header's
 * message slot names what is turned and its view ("Head · turned right · 45°"). Nothing is drawn on the stage.
 *
 * The arithmetic of a drag is `createTurnTracker` (pure): a view every `step` pixels from where the drag started, a few
 * pixels of hysteresis on each boundary so a pointer resting on one never flickers between two views, the axis chosen once
 * by the first clear movement, and a quick flick turning exactly one view whatever its length. The engine does the turning
 * (`stepBoxTurn` inside one open gesture, docs/engine/boxes.md "Commands").
 */
import {t as interfaceText} from '../localization.mjs';
import {findFigureType} from '../figure-types.mjs';

/** Pixels of drag a view. */
export const TURN_STEP_PX = 24;
/** Pixels past a boundary before the view changes, either way. */
const HYSTERESIS_PX = 4;
/** Movement that chooses the axis. */
const AXIS_PX = 6;
/** A drag younger than this is a flick: at most one view. */
const FLICK_MS = 180;
/** A held Q or E repeats a view this often. */
export const KEY_REPEAT_MS = 150;

/**
 * The arithmetic of one turning drag: `move(x, y, time)` answers `{axis, steps}`, the whole views from the start along the
 * chosen axis ('x' turns, 'y' tilts; up is positive); `end(time)` the views the gesture ends on. `axes` limits the axes
 * ('x' alone for a figure, which has no tilt of its own).
 */
export function createTurnTracker({x, y, time, step = TURN_STEP_PX, hysteresis = HYSTERESIS_PX, axes = 'xy', flickMs = FLICK_MS}) {
  let axis = null, steps = 0, origin = {x, y}, last = {x, y, time};
  const distance = point => axis === 'x' ? point.x - origin.x : origin.y - point.y;
  const young = now => now - time < flickMs;
  return {
    get axis() { return axis; },
    get steps() { return steps; },
    move(px, py, now) {
      last = {x: px, y: py, time: now};
      if (!axis) {
        const dx = px - origin.x, dy = py - origin.y;
        if (Math.max(Math.abs(dx), Math.abs(dy)) < AXIS_PX) return {axis, steps};
        axis = axes.includes('y') && (!axes.includes('x') || Math.abs(dy) > Math.abs(dx)) ? 'y' : 'x';
      }
      const d = distance(last);
      while (d > (steps + 0.5) * step + hysteresis) steps++;
      while (d < (steps - 0.5) * step - hysteresis) steps--;
      // A flick turns one view: while the drag is young it never passes one, and what it travels further is let go of, so the
      // views a slower drag adds afterwards start from where the pointer is.
      if (young(now) && Math.abs(steps) > 1) {
        steps = Math.sign(steps);
        const along = steps * step;
        origin = axis === 'x' ? {x: px - along, y: origin.y} : {x: origin.x, y: py + along};
      }
      return {axis, steps};
    },
    end(now) {
      // A flick too short to reach a boundary still turns its one view.
      if (axis && steps === 0 && young(now)) {
        const d = distance(last);
        if (Math.abs(d) >= AXIS_PX) steps = Math.sign(d);
      }
      return {axis, steps};
    },
  };
}

/** A turn in degrees as a person reads it on the screen, in (-180, 180]: positive turns the front toward the viewer's right. */
export function signedDegrees(degrees) {
  const d = ((Number(degrees) % 360) + 360) % 360;
  return d > 180 ? d - 360 : d;
}

/**
 * The words of a view: front, turned right, facing right, turned away to the right, back, and the same to the left. `form`
 * is 'view' for the words inside a line ("Head · turned right · 45°") and 'viewLabel' for words that stand alone (the dial).
 */
export function turnWordsKey(degrees, form = 'view') {
  const d = signedDegrees(degrees), a = Math.abs(d), side = d > 0 ? 'Right' : 'Left';
  const word = a < 1e-6 ? 'front' : Math.abs(a - 180) < 1e-6 ? 'back' : Math.abs(a - 90) < 1e-6 ? `facing${side}` : a < 90 ? `turned${side}` : `away${side}`;
  return `blocksCharacters.${form}.${word}`;
}
/** The words of a tilt: level, tilted up (its front raised), tilted down. */
export const tiltWordsKey = (degrees, form = 'view') => {
  const d = signedDegrees(degrees);
  return `blocksCharacters.${form}.${Math.abs(d) < 1e-6 ? 'level' : d > 0 ? 'tiltedUp' : 'tiltedDown'}`;
};
/** "45°", "22.5°" in the interface's language. */
export const degreesText = degrees => interfaceText('blocksCharacters.degrees', {value: {format: 'number', value: Math.abs(signedDegrees(degrees)), options: {maximumFractionDigits: 1}}});

/** "turned right · 45°", or for a tilt "tilted up · 45°". */
export function viewText({turnDegrees = 0, tiltDegrees = 0}, {tilt = false} = {}) {
  const degrees = tilt ? tiltDegrees : turnDegrees;
  return interfaceText('blocksCharacters.viewLine', {view: {messageKey: tilt ? tiltWordsKey(degrees) : turnWordsKey(degrees)}, degrees: degreesText(degrees)});
}

/** The box figure `uid` shows, as the interface reads it (`getBoxPose`), or null. */
export function boxPose(editor, uid = editor.selectedUid) {
  if (uid == null) return null;
  try { return editor.getBoxPose?.({object: uid}) ?? null; } catch { return null; }
}

/**
 * The selected figure's Angle as Properties shows and writes it, in degrees: a box figure's roll (the whole character's
 * turn in the picture, which its body's own swing does not change), any other figure's root angle less its rest.
 */
export function figureAngleDegrees(editor) {
  const roll = boxPose(editor)?.roll;
  if (Number.isFinite(roll)) return roll;
  return ((editor.object?.angles[0] ?? 0) - (editor.figure?.segments[0]?.angle_rad ?? 0)) * 180 / Math.PI;
}

/** Whether figure type `typeId` is a box figure (an item too), from its definition. */
export function isBoxFigureType(editor, typeId) {
  return Boolean(findFigureType(editor.report?.figure_types, typeId)?._styk?.box);
}

/**
 * Whether `part` is the figure's body: a part at the root that carries others (a torso with its head and arms). Turning it
 * turns the whole figure, which is what a person who grabs a character by its body means; its tilt is its own (a lean).
 */
export const carriesFigure = (pose, part) => Boolean(part) && part.parent === null && pose.parts.some(entry => entry.parent === part.segment);

/**
 * What a turn acts on for the part with segment id `segment` of the box figure `pose` describes (none: the whole figure):
 * `{pose, part, whole, name, view, figureName}`. `whole` turns the figure's facing (no part, or its body); a tilt is the part's.
 */
export function turnTargetOf(editor, pose, segment) {
  const part = segment != null ? pose.parts.find(entry => entry.segment === segment) ?? null : null;
  const figureName = findFigureType(editor.report.figure_types, pose.figure)?.name || interfaceText('inspectorView.figure');
  const whole = !part || carriesFigure(pose, part);
  return {pose, part, whole, figureName, name: whole ? figureName : part.name, view: whole ? pose.view : part.view, tiltView: part?.view ?? null};
}

/** What a turn of the selection acts on (`turnTargetOf`), or null when the selection is not one box figure. */
export function turnTarget(editor) {
  if (editor.selectedUids?.size !== 1) return null;
  const pose = boxPose(editor);
  return pose ? turnTargetOf(editor, pose, editor.figure?.segments?.[editor.selectedJoint]?.segment_id) : null;
}

/** The step a turn or a tilt of `target` takes, as `stepBoxTurn`'s options. */
export function stepOptions(target, direction, tilt = false) {
  if (tilt) return target.part ? {segment: target.part.segment, tilt: direction} : null;
  return target.whole ? {turn: direction} : {segment: target.part.segment, turn: direction};
}

/**
 * Turning on the stage and by keys. `app` is what the Blocks interface reaches of the app (characters.mjs): the editor,
 * the stage's overlay and viewport, `worldPoint(event)`, `pick(point, options)`, the depth key's state and the message slot.
 * Answers `{held(down), run(id, event, modifiers), release(id), message(), cancel()}` for the app's key handling and its
 * message slot.
 */
export function installBoxTurning(app) {
  const {editor, overlay} = app;
  let gesture = null, keyHold = null, flash = null;

  const say = () => app.syncModeMessage();
  const animating = () => app.workspace() === 'animate';

  // ---- the stage gesture

  /** What a press with the depth key held at `point` turns: a part, the figure's body, or the whole figure; null for anything else. */
  function pressTarget(point) {
    const hit = app.pick(point, {artwork: true});
    if (!hit || hit.uid == null || !isBoxFigureType(editor, hit.g?.obj?.figure_type_id ?? hit.g?.fig?.figure_type_id)) return null;
    return hit;
  }

  function begin(event) {
    if (gesture || !app.depthHeld() || !animating() || event.button !== 0 || !event.isPrimary) return false;
    const point = app.worldPoint(event), hit = pressTarget(point);
    if (!hit) return false;
    event.preventDefault(); event.stopImmediatePropagation();
    app.pause(); app.finishEdit();
    app.viewport.focus({preventScroll: true});
    const joint = hit.joint >= 0 ? hit.joint : -1;
    editor.select(hit.uid, joint);
    const pose = boxPose(editor, hit.uid);
    if (!pose) return true;
    const target = turnTargetOf(editor, pose, joint >= 0 ? editor.figure?.segments?.[joint]?.segment_id : null);
    if (!editor.beginDrag('Turn')) return true;
    overlay.setPointerCapture(event.pointerId);
    gesture = {pointer: event.pointerId, uid: hit.uid, target, applied: {x: 0, y: 0},
      tracker: createTurnTracker({x: event.clientX, y: event.clientY, time: event.timeStamp, axes: target.part ? 'xy' : 'x'})};
    say();
    return true;
  }

  /** Brings the views the drag has applied to `steps` along `axis`. */
  function apply(axis, steps) {
    const delta = steps - gesture.applied[axis];
    const options = delta && stepOptions(gesture.target, delta, axis === 'y');
    if (!options) return;
    editor.stepBoxTurn(options);
    gesture.applied[axis] = steps;
    // The stage and Properties follow each view (the dial is painted in place).
    app.requestRender(); app.queueUI();
    say();
  }

  function move(event) {
    if (!gesture || event.pointerId !== gesture.pointer) return;
    event.preventDefault(); event.stopImmediatePropagation();
    // Esc or another command ended the session's gesture: this one ends with it.
    if (!editor.dragging) { finish(false); return; }
    for (const sample of event.getCoalescedEvents?.() ?? [event]) {
      const {axis, steps} = gesture.tracker.move(sample.clientX, sample.clientY, sample.timeStamp ?? event.timeStamp);
      if (axis) apply(axis, steps);
    }
  }

  function finish(commit, event) {
    const ended = gesture;
    if (!ended) return;
    if (commit && editor.dragging) {
      const {axis, steps} = ended.tracker.end(event?.timeStamp ?? performance.now());
      if (axis) apply(axis, steps);
    }
    gesture = null;
    if (overlay.hasPointerCapture?.(ended.pointer)) overlay.releasePointerCapture(ended.pointer);
    if (editor.dragging) commit ? editor.commitDrag() : editor.cancelDrag();
    app.queueUI(); app.requestRender(); say();
  }

  const guard = app.guarded;
  const down = guard(event => { begin(event); });
  const moved = guard(event => move(event));
  const up = guard(event => {
    if (!gesture || event.pointerId !== gesture.pointer) return;
    event.preventDefault(); event.stopImmediatePropagation();
    finish(event.type === 'pointerup', event);
  });
  // Before the stage's own handlers, which never see a turning drag.
  overlay.addEventListener('pointerdown', down, {capture: true});
  overlay.addEventListener('pointermove', moved, {capture: true});
  overlay.addEventListener('pointerup', up, {capture: true});
  overlay.addEventListener('pointercancel', up, {capture: true});
  overlay.addEventListener('lostpointercapture', event => { if (gesture && event.pointerId === gesture.pointer) guard(() => finish(true, event))(); });

  // ---- keys: Q and E (Shift: tilt), a hold is one step of history

  const KEYS = {'box-turn-left': -1, 'box-turn-right': 1};
  function stepSelection(direction, tilt) {
    const target = turnTarget(editor), options = target && stepOptions(target, direction, tilt);
    if (options) editor.stepBoxTurn(options);
    return Boolean(options);
  }
  /** A held Q or E: the first press steps at once, the key's repeats a view each KEY_REPEAT_MS, the release commits. */
  function run(id, event, {shift = false} = {}) {
    const direction = KEYS[id];
    if (!direction || !animating() || gesture) return false;
    const now = event?.timeStamp ?? performance.now();
    if (keyHold && keyHold.id === id) {
      if (now - keyHold.at < KEY_REPEAT_MS) return true;
      keyHold.at = now;
    } else {
      endKeyHold(true);
      if (!turnTarget(editor)) { flashNothing(); return true; }
      app.pause(); app.finishEdit();
      keyHold = {id, at: now, tilt: shift, open: editor.beginDrag('Turn')};
    }
    try { stepSelection(direction, shift); }
    catch (error) { endKeyHold(false); throw error; }
    app.requestRender(); app.queueUI(); say();
    return true;
  }
  function endKeyHold(commit) {
    const hold = keyHold;
    keyHold = null;
    if (hold?.open && editor.dragging) commit ? editor.commitDrag() : editor.cancelDrag();
  }
  function release(id) {
    if (!KEYS[id] || keyHold?.id !== id) return false;
    endKeyHold(true);
    app.queueUI(); say();
    return true;
  }
  /** Q or E with nothing to turn says so for a moment, in the message slot. */
  function flashNothing() {
    clearTimeout(flash?.timer);
    flash = {timer: setTimeout(() => { flash = null; say(); }, 1600)};
    say();
  }

  // ---- the message slot

  /** The mode message while D is held, a turn is under way, or Q/E found nothing to turn: `stageHead.showMode`'s argument. */
  function message() {
    if (!animating()) return null;
    if (flash) return {key: 'box-turn-nothing', icon: 'rotate', title: interfaceText('blocksCharacters.turn.selectFirst'), titleKey: 'blocksCharacters.turn.selectFirst', message: ''};
    if (!gesture && !keyHold && !app.depthHeld()) return null;
    const target = turnTarget(editor);
    if (!target) {
      // D keeps its meaning for 3D rigs: the hint shows only where there is a box figure to turn.
      if (!app.depthHeld() || !app.hasBoxFigures()) return null;
      return {key: 'box-turn', icon: 'rotate', title: interfaceText('blocksCharacters.turn.hintTitle'), message: interfaceText('blocksCharacters.turn.hint')};
    }
    // A tilt names the part it tilts; a turn what it turns (the whole figure for its body).
    const tilt = Boolean(target.part) && (gesture ? gesture.tracker.axis === 'y' : Boolean(keyHold?.tilt));
    const name = tilt ? target.part.name : target.name, view = tilt ? target.tiltView : target.view;
    return {key: 'box-turn', icon: 'rotate', title: name, message: `· ${viewText(view, {tilt})}`};
  }

  return {
    /** The depth key went down or up (the app's held-key handling). */
    held() { say(); },
    run, release, message,
    get active() { return Boolean(gesture || keyHold); },
    cancel() { if (gesture) finish(false); endKeyHold(false); },
  };
}
