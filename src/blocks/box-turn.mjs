/**
 * Turning a box figure on the stage and by keys (docs/BLOCKS.md, "Box figures" › In the interface): hold the depth key (D),
 * take a part where you like and pull: the point of the part under the pointer follows the pointer, the part turning and
 * tilting together in whole views, so a drag sideways across a head seen from the front turns it, up tilts it, and from the
 * side a drag up at the face raises the face (box-grab.mjs does the arithmetic). Over the figure's body (its trunk) the drag
 * turns the whole figure and leans the body; over the figure's origin, or over no figure while one box figure is selected, it
 * acts on the selection as Q and E do, held by a point in front of it. Q and E turn the selection a view, with Shift they tilt
 * (the whole figure's tilt is its body's lean); a held key repeats a few views a second and the whole hold is one history step,
 * as a drag is. Nothing is drawn on the stage for turning: while D is held the stage header's message slot names what a drag
 * would turn and its view ("Head · front · 0° · drag to turn it"), and while a turn is under way what turns and its view
 * ("Head · turned right · 45° · tilted up · 45°"). A view named or chosen anywhere is the view the part is seen in on the screen
 * (`seenView`, `turnFor`), not the turn it stores relative to its parent.
 *
 * What a press turns is `pressTargetAt` (pure). The arithmetic of a drag (box-grab.mjs) is loaded when turning is installed, after the
 * page's launch, which does not need it; a press before it has arrived turns nothing. The engine does the turning (`stepBoxTurn` inside one open gesture,
 * docs/engine/boxes.md "Commands"). `createTurnTracker` is the sideways scrub of Properties' Tilt label (box-sections.mjs).
 */
import {t as interfaceText} from '../localization.mjs';
import {findFigureType} from '../figure-types.mjs';

/** Pixels of a scrub a view. */
export const TURN_STEP_PX = 24;
/** Pixels past a boundary before the view changes, either way. */
const HYSTERESIS_PX = 4;
/** Movement before a quick scrub turns its one view. */
const FLICK_PX = 6;
/** A scrub younger than this is a flick: at most one view. */
const FLICK_MS = 180;
/** A held Q or E repeats a view this often. */
export const KEY_REPEAT_MS = 150;

/**
 * The arithmetic of a sideways scrub (Properties' Tilt label, pure): `move(x, y, time)` answers `{axis: 'x', steps}`, the whole
 * views from the start (a view every `step` pixels to the right); `end(time)` the views the gesture ends on. A boundary needs
 * `hysteresis` pixels past it either way, so a pointer resting on one never flickers between two views, and a quick flick turns
 * exactly one view whatever its length.
 */
export function createTurnTracker({x, time, step = TURN_STEP_PX, hysteresis = HYSTERESIS_PX, flickMs = FLICK_MS}) {
  let steps = 0, origin = x, last = {x, time};
  const young = now => now - time < flickMs;
  return {
    get axis() { return 'x'; },
    get steps() { return steps; },
    move(px, py, now) {
      last = {x: px, time: now};
      const d = px - origin;
      while (d > (steps + 0.5) * step + hysteresis) steps++;
      while (d < (steps - 0.5) * step - hysteresis) steps--;
      // A flick turns one view: while the scrub is young it never passes one, and what it travels further is let go of, so the
      // views a slower scrub adds afterwards start from where the pointer is.
      if (young(now) && Math.abs(steps) > 1) {
        steps = Math.sign(steps);
        origin = px - steps * step;
      }
      return {axis: 'x', steps};
    },
    end(now) {
      // A flick too short to reach a boundary still turns its one view.
      const d = last.x - origin;
      if (steps === 0 && young(now) && Math.abs(d) >= FLICK_PX) steps = Math.sign(d);
      return {axis: 'x', steps};
    },
  };
}

/** A turn in degrees as a person reads it on the screen, in (-180, 180]: positive turns the front toward the viewer's right. */
export function signedDegrees(degrees) {
  const d = ((Number(degrees) % 360) + 360) % 360;
  return d > 180 ? d - 360 : d;
}

/** The view's index (0 at the front, counting toward the viewer's right) as degrees in (-180, 180]. */
export const viewDegrees = (index, steps) => signedDegrees(index * 360 / steps);
/** The index of `degrees` among `steps` views (the nearest, a half away from zero, as the engine rounds: `step_index`). */
export function viewIndex(degrees, steps) {
  const step = 360 / steps, n = Math.sign(degrees) * Math.round(Math.abs(degrees) / step);
  return ((n % steps) + steps) % steps;
}

// ---- the view a part is seen in

/** A part's own turn in whole views of `steps` (its `view` as the engine rounds it, else its stored turn rounded the same way). */
const ownTurn = (entry, steps) => entry.view && entry.view.steps === steps ? entry.view.turn : viewIndex(Number(entry.turn) || 0, steps);
const wrap = (index, steps) => ((index % steps) + steps) % steps;

/**
 * The turns of the box figure `pose` (`getBoxPose`) from its facing down to the part with segment id `segment` (null: the facing
 * alone), added up in whole views and wrapped into 0..steps: the view a part is seen in as the figure stands, unmirrored. Each part
 * turns about its parent's upright axis, so down a chain with no rest or tilt in it this is exactly where the engine sees the part
 * from (its `seen`); where a part above leans it is still what a person means: a head on a leaning body faces where the body faces
 * plus its own turn.
 */
function turnsDownTo(pose, segment) {
  const steps = pose.steps, bySegment = new Map(pose.parts.map(entry => [entry.segment, entry]));
  let sum = pose.view && pose.view.steps === steps ? pose.view.turn : viewIndex(Number(pose.facing) || 0, steps);
  // At most one visit a part: a damaged chain that loops never hangs the interface.
  for (let entry = bySegment.get(segment), left = pose.parts.length; entry && left > 0; entry = bySegment.get(entry.parent), left--) sum += ownTurn(entry, steps);
  return wrap(sum, steps);
}

/**
 * The view the part with segment id `segment` of the box figure `pose` describes is seen in, as a person reads it on the screen
 * (null: the whole figure, its facing): `{turn, steps, turnDegrees}`, `turn` the view's index, 0 at the front counting toward the
 * viewer's right. It is the figure's facing plus the turns of every part from the root down to it (`turnsDownTo`). A figure drawn
 * mirrored (its mirror flag) shows every view the other way round: its front points to the screen's left when it faces right.
 * The one rule for what the dial, Properties' words and the message slot say of a turn; `turnFor` is its inverse.
 */
export function seenView(pose, segment = null, {mirrored = false} = {}) {
  const steps = pose.steps, sum = turnsDownTo(pose, segment), turn = mirrored ? wrap(-sum, steps) : sum;
  return {turn, steps, turnDegrees: viewDegrees(turn, steps)};
}

/**
 * The turn to store for the part with segment id `segment` (null: the figure's facing) so that it is seen in view `index`
 * (`seenView`'s `turn`): the chosen view less what its parent shows, in degrees in (-180, 180].
 */
export function turnFor(pose, segment, index, {mirrored = false} = {}) {
  const steps = pose.steps, seen = mirrored ? -index : index;
  const above = segment == null ? 0 : turnsDownTo(pose, pose.parts.find(entry => entry.segment === segment)?.parent ?? null);
  return viewDegrees(wrap(seen - above, steps), steps);
}

/** Whether the figure `uid` is drawn mirrored (its mirror flag, as the engine reads it: any value but none). */
export const drawnMirrored = (editor, uid) => Boolean(editor.evaluatedFrame?.objects?.find(object => object.unique_id === uid)?.image_text_flags);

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
 * `{pose, part, whole, mirrored, name, view, figureName, tiltPart, tiltView}`. `whole` turns the figure's facing (no part, or its
 * body); `view` is the view it is seen in (`seenView`: its turn as the screen shows it, its tilt its own); a tilt tilts
 * `tiltPart`: the part, or for the whole figure its body (a lean); null for a figure without a body. A tilt is the part's own,
 * in its parent's frame (`tiltView`): tilts about axes a turn lies between do not add up.
 */
export function turnTargetOf(editor, pose, segment) {
  const part = segment != null ? pose.parts.find(entry => entry.segment === segment) ?? null : null;
  const figureName = findFigureType(editor.report.figure_types, pose.figure)?.name || interfaceText('inspectorView.figure');
  const whole = !part || isBody(pose, part), tiltPart = part ?? trunkOf(pose), mirrored = drawnMirrored(editor, pose.object);
  const view = {...(whole ? pose.view : part.view), ...seenView(pose, whole ? null : part.segment, {mirrored})};
  return {pose, part, whole, mirrored, figureName, name: whole ? figureName : part.name, view, tiltPart, tiltView: tiltPart?.view ?? null};
}

/**
 * What sets `target` (`turnTargetOf`) to be seen in view `index`: `setBoxFacing`'s options for the whole figure, `setBoxPart`'s for
 * a part (`turnFor`). One call, so one history step.
 */
export function turnSetting(target, index) {
  const {pose, mirrored} = target;
  return target.whole ? {facing: turnFor(pose, null, index, {mirrored})} : {segment: target.part.segment, turn: turnFor(pose, target.part.segment, index, {mirrored})};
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

/**
 * The step a turn or a tilt of `target` takes, as `stepBoxTurn`'s options: a view either way from where it is seen (positive
 * toward the viewer's right, so the stored turn goes the other way on a figure drawn mirrored), or a tilt (positive up).
 */
export function stepOptions(target, direction, tilt = false) {
  if (tilt) return target.tiltPart ? {segment: target.tiltPart.segment, tilt: direction} : null;
  const turn = target.mirrored ? -direction : direction;
  return target.whole ? {turn} : {segment: target.part.segment, turn};
}

/**
 * Turning on the stage and by keys. `app` is what the Blocks interface reaches of the app (characters.mjs): the editor, the
 * app's state (its view's scale), the stage's overlay and viewport, `worldPoint(event)`, `pick(point)` (the stage's handle
 * there), `pickArtwork(point)` (the figure and part whose faces are there), the depth key's state and the message slot.
 * Answers `{held(down), run(id, event, modifiers), release(id), message(), cancel(), ready}` for the app's key handling and its
 * message slot; `ready` settles once the arithmetic of a drag has arrived.
 */
export function installBoxTurning(app) {
  const {editor, overlay} = app;
  let gesture = null, keyHold = null, flash = null, pointerAt = null, hover = null, arithmetic = null;
  const ready = import('./box-grab.mjs').then(module => { arithmetic = module; }, error => app.fail?.(error));

  const say = () => app.syncModeMessage();
  const animating = () => app.workspace() === 'animate';

  // ---- what a press turns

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
  /** What a drag would turn now: under the pointer while D is held (null while it is not), for the message slot. */
  function syncHover() {
    const next = !gesture && app.depthHeld() && animating() && pointerAt ? pressAt(pointerAt) : null;
    const changed = next?.uid !== hover?.uid || next?.joint !== hover?.joint;
    hover = next;
    if (changed) say();
  }

  /**
   * How a drag pressed at `point` (scene units, at `time`) holds `target` (found as `found`): a point of the part it turns (for
   * the whole figure, of its body) and the walk through its views (box-grab.mjs), and the part that tilts. The point is the one
   * under the press, or for a press beside the part (its figure's origin, the stage beside the selection) one in front of it.
   * Null when the engine does not say how the part is drawn.
   */
  function grip(target, found, point, time) {
    if (!arithmetic) return null;
    const {createGrabTracker, frontPoint, grabFrame, grabPoint} = arithmetic;
    const {pose} = target, root = pose.parts.find(entry => entry.parent === null && !entry.node);
    const grab = target.whole ? (target.tiltPart ?? root)?.segment : target.part.segment;
    // The whole figure leans by its body's tilt, which moves the point held only when it is on the body.
    const tilt = target.tiltPart && (!target.whole || target.tiltPart.segment === grab) ? target.tiltPart.segment : null;
    const frame = grab == null ? null : grabFrame(pose, findFigureType(editor.report.figure_types, pose.figure), {grab, whole: target.whole, tilt});
    if (!frame) return null;
    const held = (found.from === 'part' ? grabPoint(frame, point) : null) ?? frontPoint(frame);
    const pixels = Math.abs(Number(app.state?.view?.scale)) || 1;
    return {tilt, tracker: createGrabTracker({place: (turn, tilted) => frame.place(turn, tilted, held.point), shows: (turn, tilted) => frame.shows(turn, tilted, held.normal),
      at: point, time, pixels, views: frame.steps, tilts: tilt != null})};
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
    const target = targetOf(found), held = target && grip(target, found, point, event.timeStamp);
    if (!held) return true;
    if (!editor.beginDrag('Turn')) return true;
    overlay.setPointerCapture(event.pointerId);
    gesture = {pointer: event.pointerId, found, target, tilt: held.tilt, tracker: held.tracker, applied: {turn: 0, tilt: 0}};
    hover = null;
    say();
    return true;
  }

  /** Brings the views the drag has applied to `turn` and `tilt` (from where it started): the facing and the body's lean for the
   * whole figure, else the part's own turn and tilt in one step. */
  function apply({turn, tilt}) {
    const dTurn = turn - gesture.applied.turn, dTilt = tilt - gesture.applied.tilt;
    if (!dTurn && !dTilt) return;
    if (!gesture.target.whole) editor.stepBoxTurn({segment: gesture.target.part.segment, ...(dTurn ? {turn: dTurn} : {}), ...(dTilt ? {tilt: dTilt} : {})});
    else {
      if (dTurn) editor.stepBoxTurn({turn: dTurn});
      if (dTilt) editor.stepBoxTurn({segment: gesture.tilt, tilt: dTilt});
    }
    gesture.applied = {turn, tilt};
    // The stage and Properties follow each view (the dial is painted in place).
    app.requestRender(); app.queueUI();
    say();
  }

  function move(event) {
    if (!gesture || event.pointerId !== gesture.pointer) {
      // Where the pointer is, for the message while D is held.
      if (event.isPrimary !== false) { pointerAt = app.worldPoint(event); if (app.depthHeld()) syncHover(); }
      return;
    }
    event.preventDefault(); event.stopImmediatePropagation();
    // Esc or another command ended the session's gesture: this one ends with it.
    if (!editor.dragging) { finish(false); return; }
    for (const sample of event.getCoalescedEvents?.() ?? [event]) {
      const point = app.worldPoint(sample);
      apply(gesture.tracker.move(point.x, point.y, sample.timeStamp ?? event.timeStamp));
    }
    pointerAt = app.worldPoint(event);
  }

  function finish(commit, event) {
    const ended = gesture;
    if (!ended) return;
    if (commit && editor.dragging) apply(ended.tracker.end(event?.timeStamp ?? performance.now()));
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

  /** "turned right · 45°", and its tilt when it has one ("… · tilted up · 45°"): the view of what a drag turns. */
  const both = target => {
    const tilt = target.tiltView && Math.abs(signedDegrees(target.tiltView.tiltDegrees)) > 1e-6 ? ` · ${viewText(target.tiltView, {tilt: true})}` : '';
    return `${viewText(target.view)}${tilt}`;
  };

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
    if (keyHold) {
      // A key turns or tilts: a tilt names the part it tilts (the body, for the whole figure), a turn what it turns.
      const tilt = Boolean(target.tiltPart && keyHold.tilt);
      return {key: 'box-turn', icon: 'rotate', title: tilt ? target.tiltPart.name : target.name, message: `· ${viewText(tilt ? target.tiltView : target.view, {tilt})}`};
    }
    const how = gesture ? '' : ` · ${interfaceText('blocksCharacters.turn.drag')}`;
    return {key: 'box-turn', icon: 'rotate', title: target.name, message: `· ${both(target)}${how}`};
  }

  return {
    /** The depth key went down or up (the app's held-key handling). */
    held() { syncHover(); say(); },
    run, release, message,
    ready,
    get active() { return Boolean(gesture || keyHold); },
    cancel() { if (gesture) finish(false); endKeyHold(false); },
  };
}
