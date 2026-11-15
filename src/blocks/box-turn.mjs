/**
 * Turning a box figure on the stage and by keys (docs/BLOCKS.md, "Box figures" › In the interface): hold the depth key (D)
 * and drag sideways over a part to turn it a view at a time, up or down to tilt it; over the figure's body (its trunk) the
 * drag turns the whole figure sideways and leans the body up or down; over the figure's origin, or over no figure while one
 * box figure is selected, it acts on the selection as Q and E do. Q and E turn the selection a view, with Shift they tilt (the
 * whole figure's tilt is its body's lean); a held key repeats a few views a second and the whole hold is one history step, as
 * a drag is. While D is held the part a drag would turn is outlined on the stage (box-turn-cue.mjs), and the stage header's
 * message slot names it, its view and which way to drag ("Head · front · 0° · drag sideways to turn, up to tilt"); while a
 * turn is under way it names what turns and its view ("Head · turned right · 45°").
 *
 * The arithmetic of a drag is `createTurnTracker` (pure): a view every `step` pixels from where the drag started, a few
 * pixels of hysteresis on each boundary so a pointer resting on one never flickers between two views, the axis the one the
 * drag has gone further along until its first view (then held), and a quick flick turning exactly one view whatever its
 * length. What a press turns is `pressTargetAt` (pure). The engine does the turning (`stepBoxTurn` inside one open gesture,
 * docs/engine/boxes.md "Commands").
 */
import {t as interfaceText} from '../localization.mjs';
import {findFigureType} from '../figure-types.mjs';
import {createTurnCue} from './box-turn-cue.mjs';

/** Pixels of drag a view. */
export const TURN_STEP_PX = 24;
/** Pixels past a boundary before the view changes, either way. */
const HYSTERESIS_PX = 4;
/** Movement before a drag has an axis. */
const AXIS_PX = 6;
/** A drag younger than this is a flick: at most one view. */
const FLICK_MS = 180;
/** A held Q or E repeats a view this often. */
export const KEY_REPEAT_MS = 150;

/**
 * The arithmetic of one turning drag: `move(x, y, time)` answers `{axis, steps}`, the whole views from the start along the
 * drag's axis ('x' turns, 'y' tilts; up is positive); `end(time)` the views the gesture ends on. `axes` limits the axes ('x'
 * alone for a control that only turns). The axis is the one the drag has gone further along, from its first 6 px until its
 * first view, and then it holds: a drag that starts a little sideways and goes on up tilts, and one that has turned a view
 * never starts tilting.
 */
export function createTurnTracker({x, y, time, step = TURN_STEP_PX, hysteresis = HYSTERESIS_PX, axes = 'xy', flickMs = FLICK_MS}) {
  let axis = null, steps = 0, held = false, origin = {x, y}, last = {x, y, time};
  const distance = point => axis === 'x' ? point.x - origin.x : origin.y - point.y;
  const young = now => now - time < flickMs;
  return {
    get axis() { return axis; },
    get steps() { return steps; },
    move(px, py, now) {
      last = {x: px, y: py, time: now};
      if (!held) {
        const dx = px - origin.x, dy = py - origin.y;
        if (!axis && Math.max(Math.abs(dx), Math.abs(dy)) < AXIS_PX) return {axis, steps};
        axis = axes.includes('y') && (!axes.includes('x') || Math.abs(dy) > Math.abs(dx)) ? 'y' : 'x';
      }
      const d = distance(last);
      while (d > (steps + 0.5) * step + hysteresis) steps++;
      while (d < (steps - 0.5) * step - hysteresis) steps--;
      if (steps) held = true;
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
 * The figure's trunk (its body): the part at the root that carries others (a torso with its head and arms), or the one part at
 * its root when that carries nothing (a slime, an item). Null for a figure without one (several parts at its root, none
 * carrying another).
 */
export function trunkOf(pose) {
  const roots = pose.parts.filter(entry => entry.parent === null && !entry.node);
  return roots.find(root => pose.parts.some(entry => entry.parent === root.segment)) ?? (roots.length === 1 ? roots[0] : null);
}
/**
 * Whether `part` is the figure's body (`trunkOf`). Turning it turns the whole figure, which is what a person who grabs a
 * character by its body means; its tilt is its own (a lean).
 */
export const isBody = (pose, part) => Boolean(part) && trunkOf(pose)?.segment === part.segment;

/**
 * What a turn acts on for the part with segment id `segment` of the box figure `pose` describes (none: the whole figure):
 * `{pose, part, whole, name, view, figureName, tiltPart, tiltView}`. `whole` turns the figure's facing (no part, or its body);
 * a tilt tilts `tiltPart`: the part, or for the whole figure its body (a lean); null for a figure without a body.
 */
export function turnTargetOf(editor, pose, segment) {
  const part = segment != null ? pose.parts.find(entry => entry.segment === segment) ?? null : null;
  const figureName = findFigureType(editor.report.figure_types, pose.figure)?.name || interfaceText('inspectorView.figure');
  const whole = !part || isBody(pose, part), tiltPart = part ?? trunkOf(pose);
  return {pose, part, whole, figureName, name: whole ? figureName : part.name, view: whole ? pose.view : part.view, tiltPart, tiltView: tiltPart?.view ?? null};
}

/** The figure type of what the figure `uid` shows on the current frame, or null. */
const typeOf = (editor, uid) => editor.evaluatedFrame?.objects?.find(object => object.unique_id === uid)?.figure_type_id ?? null;
/** Whether the figure `uid` is a box figure. */
export const isBoxFigure = (editor, uid) => uid != null && isBoxFigureType(editor, typeOf(editor, uid));
/** Whether the figure `uid` has parts posed in depth (a 3D rig), which D poses. */
const posesInDepth = (editor, uid) => Boolean(findFigureType(editor.report.figure_types, typeOf(editor, uid))?.segments?.some(segment => segment._stykRig?.spatial));
/** The segment id of joint `joint` of the figure `uid` (none for -1). */
function segmentOf(editor, uid, joint) {
  if (!(joint >= 0)) return null;
  return findFigureType(editor.report.figure_types, typeOf(editor, uid))?.segments?.[joint]?.segment_id ?? null;
}

/**
 * What a drag with the depth key held turns, from what is under the pointer (pure): `handle` the stage's handle there (or
 * null), `artwork` the artwork pick there (`{uid, part, parts}`, or null), `selected` `{uid, joint, count}`, `isBox(uid)` and
 * `posesInDepth(uid)` (a figure with 3D parts).
 * Answers `{uid, joint, from}` (`joint` -1: the whole figure), or null where the stage's own depth posing keeps the press:
 *
 * - a box figure's origin handle: that figure as a whole ('origin');
 * - a box figure's faces: the part under the pointer, or the selected part while it is among the parts there (as a click
 *   selects), whatever the tool and whether joints are shown ('part');
 * - no figure: the selection, when it is one box figure ('selection');
 * - a joint of a figure with 3D parts, or the artwork of any figure that is not a box figure: null (D poses 3D parts in
 *   depth there); the joints of any other figure are passed over, as a box figure's are.
 */
export function pressTargetAt({handle = null, artwork = null, selected = null, isBox, posesInDepth = () => false}) {
  if (handle?.uid != null) {
    if (!isBox(handle.uid) && posesInDepth(handle.uid)) return null;
    if (handle.kind === 'origin' && isBox(handle.uid)) return {uid: handle.uid, joint: -1, from: 'origin'};
  }
  if (artwork?.uid != null) {
    if (!isBox(artwork.uid)) return null;
    if (!Number.isInteger(artwork.part)) return {uid: artwork.uid, joint: -1, from: 'part'};
    const parts = artwork.parts ?? [artwork.part];
    const keep = artwork.uid === selected?.uid && selected.joint >= 0 && parts.includes(selected.joint);
    return {uid: artwork.uid, joint: keep ? selected.joint : artwork.part, from: 'part'};
  }
  if (selected?.count === 1 && isBox(selected.uid)) return {uid: selected.uid, joint: selected.joint >= 0 ? selected.joint : -1, from: 'selection'};
  return null;
}

/** What a turn of the selection acts on (`turnTargetOf`), or null when the selection is not one box figure. */
export function turnTarget(editor) {
  if (editor.selectedUids?.size !== 1) return null;
  const pose = boxPose(editor);
  return pose ? turnTargetOf(editor, pose, editor.figure?.segments?.[editor.selectedJoint]?.segment_id) : null;
}

/** The step a turn or a tilt of `target` takes, as `stepBoxTurn`'s options. */
export function stepOptions(target, direction, tilt = false) {
  if (tilt) return target.tiltPart ? {segment: target.tiltPart.segment, tilt: direction} : null;
  return target.whole ? {turn: direction} : {segment: target.part.segment, turn: direction};
}

/**
 * Turning on the stage and by keys. `app` is what the Blocks interface reaches of the app (characters.mjs): the editor,
 * the stage's overlay and viewport, `worldPoint(event)`, `pick(point)` (the stage's handle there), `pickArtwork(point)` (the
 * figure and part whose faces are there), the depth key's state, the message slot and `requestOverlayRender()`. Answers
 * `{held(down), run(id, event, modifiers), release(id), message(), drawOverlay(ctx, project), cancel()}` for the app's key
 * handling, its message slot and its overlay.
 */
export function installBoxTurning(app) {
  const {editor, overlay} = app;
  let gesture = null, keyHold = null, flash = null, pointerAt = null;
  const cue = createTurnCue({editor, pickArtwork: point => app.pickArtwork?.(point) ?? null, requestOverlayRender: () => app.requestOverlayRender?.()});

  const say = () => app.syncModeMessage();
  const animating = () => app.workspace() === 'animate';

  // ---- what a press turns, and the cue of it

  /** What a press with the depth key held at `point` (scene units) turns (`pressTargetAt`), or null. */
  function pressAt(point) {
    if (!point) return null;
    const handle = app.pick(point), artwork = app.pickArtwork?.(point) ?? null;
    return pressTargetAt({handle, artwork, isBox: uid => isBoxFigure(editor, uid), posesInDepth: uid => posesInDepth(editor, uid),
      selected: {uid: editor.selectedUid, joint: editor.selectedJoint, count: editor.selectedUids?.size ?? 0}});
  }
  /** The turn target (`turnTargetOf`) of `found` (`pressTargetAt`'s answer), or null. */
  function targetOf(found) {
    const pose = found && boxPose(editor, found.uid);
    return pose ? {...turnTargetOf(editor, pose, segmentOf(editor, found.uid, found.joint)), uid: found.uid, joint: found.joint} : null;
  }
  /** What a drag would turn now: under the pointer while D is held (null while it is not). */
  let hover = null;
  function syncHover() {
    const next = !gesture && app.depthHeld() && animating() && pointerAt ? pressAt(pointerAt) : null;
    const changed = next?.uid !== hover?.uid || next?.joint !== hover?.joint;
    hover = next;
    syncCue();
    if (changed) say();
  }
  /** The cue shows the gesture's target while it runs, else what a drag would turn while D is held. */
  function syncCue() {
    const target = gesture ? gesture.target : app.depthHeld() && animating() && !keyHold ? targetOf(hover) : null;
    cue.show(target && {uid: target.uid, joint: target.whole ? -1 : target.joint, seed: gesture ? null : pointerAt});
  }

  // ---- the stage gesture

  function begin(event) {
    if (gesture || !app.depthHeld() || !animating() || event.button !== 0 || !event.isPrimary) return false;
    const point = app.worldPoint(event), found = pressAt(point);
    if (!found) return false;
    event.preventDefault(); event.stopImmediatePropagation();
    app.pause(); app.finishEdit();
    app.viewport.focus({preventScroll: true});
    editor.select(found.uid, found.joint);
    const target = targetOf(found);
    if (!target) return true;
    if (!editor.beginDrag('Turn')) return true;
    overlay.setPointerCapture(event.pointerId);
    gesture = {pointer: event.pointerId, found, target, applied: {x: 0, y: 0},
      tracker: createTurnTracker({x: event.clientX, y: event.clientY, time: event.timeStamp, axes: target.tiltPart ? 'xy' : 'x'})};
    hover = null;
    syncCue(); say();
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
    if (!gesture || event.pointerId !== gesture.pointer) {
      // Where the pointer is, for the cue and the message while D is held.
      if (event.isPrimary !== false) { pointerAt = app.worldPoint(event); if (app.depthHeld()) syncHover(); }
      return;
    }
    event.preventDefault(); event.stopImmediatePropagation();
    pointerAt = app.worldPoint(event);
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
    app.queueUI(); app.requestRender();
    syncHover(); say();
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
  overlay.addEventListener('pointerleave', guard(() => { if (gesture) return; pointerAt = null; syncHover(); }));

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
      const target = turnTarget(editor);
      if (!target || !stepOptions(target, direction, shift)) { flashNothing(target ? 'blocksCharacters.turn.nothingToTilt' : 'blocksCharacters.turn.selectFirst'); return true; }
      app.pause(); app.finishEdit();
      keyHold = {id, at: now, tilt: shift, open: editor.beginDrag('Turn')};
      syncCue();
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
    if (hold) syncHover();
  }
  function release(id) {
    if (!KEYS[id] || keyHold?.id !== id) return false;
    endKeyHold(true);
    app.queueUI(); say();
    return true;
  }
  /** Q or E with nothing to turn (or Shift with nothing to tilt) says so for a moment, in the message slot. */
  function flashNothing(key) {
    clearTimeout(flash?.timer);
    flash = {key, timer: setTimeout(() => { flash = null; say(); }, 1600)};
    say();
  }

  // ---- the message slot

  /** Which way a drag goes, while nothing is dragged yet: sideways turns, up or down tilts (or leans the body). */
  const dragWords = target => target.part && !target.whole ? 'blocksCharacters.turn.dragPart' : target.tiltPart ? 'blocksCharacters.turn.dragFigure' : 'blocksCharacters.turn.dragSideways';

  /** The mode message while D is held, a turn is under way, or Q/E found nothing to turn: `stageHead.showMode`'s argument. */
  function message() {
    if (!animating()) return null;
    if (flash) return {key: 'box-turn-nothing', icon: 'rotate', title: interfaceText(flash.key), titleKey: flash.key, message: ''};
    if (!gesture && !keyHold && !app.depthHeld()) return null;
    // Read again each time: the views change as the drag goes.
    const target = gesture ? targetOf(gesture.found) : keyHold ? turnTarget(editor) : targetOf(hover);
    if (!target) {
      // D keeps its meaning for 3D rigs: the hint shows only where there is a box figure to turn.
      if (!app.depthHeld() || !app.hasBoxFigures()) return null;
      return {key: 'box-turn', icon: 'rotate', title: interfaceText('blocksCharacters.turn.hintTitle'), message: interfaceText('blocksCharacters.turn.hint')};
    }
    // A tilt names the part it tilts (the body, for the whole figure); a turn what it turns (the whole figure for its body).
    const tilt = Boolean(target.tiltPart) && (gesture ? gesture.tracker.axis === 'y' : Boolean(keyHold?.tilt));
    const name = tilt ? target.tiltPart.name : target.name, view = tilt ? target.tiltView : target.view;
    const how = gesture || keyHold ? '' : ` · ${interfaceText(dragWords(target))}`;
    return {key: 'box-turn', icon: 'rotate', title: name, message: `· ${viewText(view, {tilt})}${how}`};
  }

  return {
    /** The depth key went down or up (the app's held-key handling). */
    held() { syncHover(); say(); },
    run, release, message,
    /** Draws the cue on the stage's overlay (`project`: scene to overlay pixels), after the handles. */
    drawOverlay: (ctx, project) => cue.draw(ctx, project),
    get active() { return Boolean(gesture || keyHold); },
    cancel() { if (gesture) finish(false); endKeyHold(false); },
  };
}
