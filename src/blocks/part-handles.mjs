/**
 * Moving a part of a box figure as a whole (docs/BLOCKS.md, "Box figures"): the selected part's base handle on the stage, where
 * the part hangs (an arm's shoulder, a leg's hip, the head's neck), its drag, its double-click, and the Reset rows of Properties
 * and the stage's menu. The trunk (the part that hangs from the root with its pivot at the model's origin: the body) has none:
 * moving it is moving the figure, which the figure's origin does.
 *
 * The one module that knows the engine's part offsets (docs/engine/boxes.md): `moveBoxPart({object, segment, dx, dy})` (a move
 * in scene units, as the pointer gives it), `resetBoxPart({object, segment?, what})` and `getBoxPose`'s `offset` of a part. A
 * build of the engine without them shows no base handle and no Position.
 *
 * A drag of the base costs what a drag of a joint costs: each pointer move is one `moveBoxPart` of the open gesture and a redraw
 * of the stage, nothing else. Properties and the rest of the interface follow on the release, as they do for a joint.
 *
 * Parts overlap constantly in these figures: a click takes the nearest part under the pointer, a press keeps the selected part
 * while it is under the pointer (canvas-interactions.mjs `pickCanvasSegment`'s `keep`), and a click again on the selected part
 * where others overlap it selects the one behind (the engine's pick lists them all, nearest first), the message slot saying so.
 *
 * The handle's look is the app's own: the orange of a figure's origin, which moves what it belongs to, beside the red end that
 * swings the part. Only the selected part shows it, drawn over the others, so a small character stays calm. A base that would
 * touch another handle of its figure (the head's on the body's end) is drawn and found one handle-width along the part's own
 * bone instead, so each of them is grabbed where it is drawn.
 */
import {t as interfaceText} from '../localization.mjs';
import {PIVOT_HANDLE_COLORS} from '../canvas-interactions.mjs';

/** The engine's part offsets on `editor`, or null when this build of the engine has none. */
export function partOffsets(editor) {
  if (typeof editor?.moveBoxPart !== 'function' || typeof editor.resetBoxPart !== 'function') return null;
  return {
    /** Moves part `segment` of figure `object` by `dx, dy` scene units, the open gesture's step or one of its own. */
    move: (object, segment, dx, dy) => editor.moveBoxPart({object, segment, dx, dy}),
    /** Puts back `what` of the part ('offset', 'turn', 'swing' or 'all'), or of every part with no segment: one step. */
    reset: (object, segment, what) => editor.resetBoxPart({object, ...(segment == null ? {} : {segment}), what}),
    /** Sets the part's offset, texels of the model in the figure's own frame (x right, y up). */
    set: (object, segment, offset) => editor.setBoxPart({object, segment, offset}),
  };
}

/** A part's offset from where it hangs, `[x, y]` texels (x right, y up in the figure's own frame), from `getBoxPose`'s part. */
export const offsetOf = part => Array.isArray(part?.offset) ? [Number(part.offset[0]) || 0, Number(part.offset[1]) || 0] : [0, 0];

/** The offset as Properties shows it: scene pixels at the figure's scale (`k` per texel), y down as the app's Y is. */
export const positionOf = (part, k) => { const [x, y] = offsetOf(part); return {x: x * k, y: y === 0 ? 0 : -y * k}; };

/** The offset Properties' X or Y writes: `x, y` scene pixels at `k` per texel, back in texels. */
export const offsetFor = (x, y, k) => [x / k, y === 0 ? 0 : -y / k];

/** How far from the model's origin a pivot may be and still be at it (texels): the rounding of a model moved in floating point. */
const AT_ORIGIN = 1e-6;

/**
 * Whether `segment` (a segment of a box figure's definition) is its figure's trunk: the part that hangs from the root with its
 * pivot at the model's origin, which is where the figure's origin is in every view (docs/BLOCKS.md, "A model made for posing"
 * says a figure has one). Decided from the model, never from a name: legs that hang from the root beside it are not the trunk.
 */
export function isTrunk(segment) {
  const box = segment?._stykBox;
  if (!box || typeof box !== 'object' || box.node || Number(segment.parent_id ?? 0) !== 0 || !Array.isArray(box.pivot)) return false;
  return box.pivot.every(value => Math.abs(Number(value) || 0) <= AT_ORIGIN);
}

/** Whether a part moves by a base of its own (a base handle, Position, Put back): any part but a hand and the trunk. */
const movesByBase = segment => Boolean(segment?._stykBox) && typeof segment._stykBox === 'object' && !segment._stykBox.node && !isTrunk(segment);

/** Whether part `segment` (a segment id) of box figure `definition` moves by a base of its own: Properties' Position follows this. */
export const partMovesByBase = (definition, segment) => movesByBase(definition?.segments?.find(entry => Number(entry.segment_id) === Number(segment)));

/** The selected part of a box figure, `{uid, segment, name, movable}` (not a hand: a node is its own end), or null. `movable`: it
 * moves by a base of its own (not the trunk). */
export function selectedPart(editor) {
  if (editor.selectedUids?.size !== 1 || !(editor.selectedJoint >= 0)) return null;
  const segment = editor.figure?.segments?.[editor.selectedJoint];
  if (!segment?._stykBox || segment._stykBox.node) return null;
  return {uid: editor.selectedUid, segment: Number(segment.segment_id), name: segment.name || '', movable: movesByBase(segment)};
}

/** Puts back `what` of the selected part ('offset' or 'all'), one step of history; false when there is none to put back. */
export function resetPart(editor, what = 'all') {
  const offsets = partOffsets(editor), part = selectedPart(editor);
  if (!offsets || !part) return false;
  offsets.reset(part.uid, part.segment, what);
  return true;
}

/** Scene units a texel of the selected figure: its unit times its scale. */
export function texelOf(editor, definition) {
  const unit = Number(definition?._styk?.box?.unit) || 4, scale = Number(editor.object?.scale) || 1;
  return unit * Math.abs(scale);
}

/**
 * The selected part's base, `{uid, slot, joint, segment, name, point}`, when one shows: the engine moves parts, a single figure is
 * selected with one of its parts (not a hand: a node is its own end; not the trunk, which the origin moves), and the stage is
 * posing (the select or pose tool, not Build). `point` is where the part hangs on the stage now (its segment's start, the
 * geometry's own); the handle may be drawn a little along the bone from it (`appendBaseHandle`).
 */
export function selectedBase(editor, geometry, {tool = 'select', builder = false} = {}) {
  if (builder || !['select', 'pose'].includes(tool) || !partOffsets(editor)) return null;
  if (editor.selectedUids?.size !== 1 || !(editor.selectedJoint >= 0)) return null;
  const slot = editor.selectedSlot, g = geometry?.objects?.get(slot), segment = g?.segments?.[editor.selectedJoint];
  if (!movesByBase(segment?.seg) || !segment.start) return null;
  return {uid: g.obj.unique_id, slot, joint: editor.selectedJoint, segment: Number(segment.seg.segment_id), name: segment.seg.name || '', point: segment.start};
}

/**
 * Where a base handle sized as `end` (the part's end handle) is drawn and found for a part that hangs at `start`: there, unless it
 * would touch another of `own` (its figure's handles), the head's base on the body's end; then one handle-width along the part's
 * own bone, toward its end handle, so both are grabbed where they are drawn. Never past half the way to its own end handle, so a
 * part seen small keeps its base between where it hangs and its end. Radii are scene units at the view's scale (the handles' own).
 * `along` (scene units) places it that far along the bone instead: the base being dragged stays where the press found it.
 */
function basePoint(start, end, own, along = null) {
  const dx = end.point.x - start.x, dy = end.point.y - start.y, length = Math.hypot(dx, dy);
  if (along === null) {
    const touches = own.some(handle => handle.point && Math.hypot(handle.point.x - start.x, handle.point.y - start.y) < end.radius + handle.radius);
    if (!touches) return start;
    along = Math.min(2 * end.radius, length / 2);
  }
  if (!(length > 0) || !(along > 0)) return start;
  return {x: start.x + dx * along / length, y: start.y + dy * along / length};
}

/**
 * The base being dragged, `{uid, joint, along}`: how far along its bone from where its part hangs it was drawn at the press (scene
 * units). It is drawn there until the release, under the pointer, whatever the part comes to touch or leaves on the way: a base
 * that moved off the body's end would otherwise jump a handle-width from under the pointer. One drag at a time.
 */
let held = null;

/**
 * Adds the selected part's base handle to `handles` (`getPivotHandles`'s, with its groups), in a group of its own after the others:
 * drawn last and so found first. It takes the size of the part's end handle and the origin's colour, and its place from the
 * handles' sizes (`basePoint`): a base the handles already carry (resized for a zoom) is placed afresh. Answers `handles`.
 */
export function appendBaseHandle(handles, geometry, {editor, tool, builder}) {
  if (handles.at(-1)?.kind === 'base') { handles.pop(); handles.groups?.pop(); }
  const base = selectedBase(editor, geometry, {tool, builder});
  if (!base) return handles;
  const own = handles.groups?.findLast(group => group.uid === base.uid)?.handles ?? handles.filter(handle => handle.uid === base.uid);
  const end = own.findLast(handle => handle.joint === base.joint && handle.kind === 'segment');
  if (!end) return handles;
  const along = held?.uid === base.uid && held.joint === base.joint ? held.along : null;
  const handle = {...end, kind: 'base', point: basePoint(base.point, end, own, along), action: 'move-part', color: PIVOT_HANDLE_COLORS.origin,
    selected: true, joined: false, static: false, ik: false, connector: false};
  handles.groups?.push({uid: base.uid, offset: handles.length, handles: [handle]});
  handles.push(handle);
  return handles;
}

/** How far a press may move and still be a click (CSS pixels). */
const CLICK_SLOP = 4;
/** How long the message slot says what a click on overlapping parts can reach. */
const BEHIND_MESSAGE_MS = 2600;

/**
 * The base handle's gestures on the stage. `app` is what the Blocks interface reaches of the app (characters.mjs): the editor, the
 * stage's overlay and viewport, `worldPoint(event)`, `jointAt(point)` (the handle nearest a point, as the stage finds it), the
 * depth key, the message slot. A press on the base moves the part with every move of the pointer, one step of history; a
 * double-click puts it back. Answers `{message(), menuRows(), reset(what), cancel()}`.
 */
export function installPartHandles(app) {
  const {editor, overlay} = app;
  let gesture = null, hover = null, press = null, behind = null;

  const baseAt = event => {
    if (!partOffsets(editor)) return null;
    const hit = app.jointAt(app.worldPoint(event));
    return hit?.kind === 'base' ? hit : null;
  };
  const partOf = hit => {
    const segment = hit.g?.segments?.[hit.joint]?.seg;
    return {uid: hit.uid, segment: Number(segment?.segment_id), name: segment?.name || ''};
  };
  const say = () => app.syncModeMessage();

  function begin(event) {
    if (gesture || event.button !== 0 || !event.isPrimary || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || app.depthHeld()) return;
    if (app.workspace() !== 'animate') return;
    const hit = baseAt(event);
    if (!hit) return;
    event.preventDefault(); event.stopImmediatePropagation();
    app.pause(); app.finishEdit();
    app.viewport.focus({preventScroll: true});
    if (!editor.beginDrag('Move part')) return;
    overlay.setPointerCapture(event.pointerId);
    gesture = {pointer: event.pointerId, ...partOf(hit), last: app.worldPoint(event), moved: false};
    const start = hit.g?.segments?.[hit.joint]?.start;
    held = start ? {uid: hit.uid, joint: hit.joint, along: Math.hypot(hit.point.x - start.x, hit.point.y - start.y)} : null;
    say();
  }

  function move(event) {
    if (!gesture || event.pointerId !== gesture.pointer) return;
    event.preventDefault(); event.stopImmediatePropagation();
    // Esc or another command ended the session's gesture: this one ends with it.
    if (!editor.dragging) { finish(false); return; }
    const at = app.worldPoint(event), dx = at.x - gesture.last.x, dy = at.y - gesture.last.y;
    if (!dx && !dy) return;
    // Each step moves by what the pointer moved since the last: the part keeps the place the press took on it, so nothing jumps.
    // A step is the gesture's edit and a redraw of the stage, as a joint's is: the interface and the message slot (which says the
    // same all along) follow on the release. Refreshing them on every move cost five times the edit itself (docs/engine/boxes.md, "Speed").
    partOffsets(editor)?.move(gesture.uid, gesture.segment, dx, dy);
    gesture.last = at; gesture.moved = true;
    app.requestRender();
  }

  function finish(commit) {
    const ended = gesture;
    if (!ended) return;
    gesture = null; held = null;
    if (overlay.hasPointerCapture?.(ended.pointer)) overlay.releasePointerCapture(ended.pointer);
    if (editor.dragging) commit && ended.moved ? editor.commitDrag() : editor.cancelDrag();
    app.queueUI(); app.requestRender(); say();
  }

  function reset(what = 'all') {
    if (!selectedPart(editor)) return false;
    app.pause(); app.finishEdit();
    resetPart(editor, what);
    app.queueUI(); app.requestRender();
    return true;
  }

  const guard = app.guarded;
  overlay.addEventListener('pointerdown', guard(begin), {capture: true});
  overlay.addEventListener('pointermove', guard(move), {capture: true});
  const up = guard(event => {
    if (!gesture || event.pointerId !== gesture.pointer) return;
    event.preventDefault(); event.stopImmediatePropagation();
    finish(event.type === 'pointerup');
  });
  overlay.addEventListener('pointerup', up, {capture: true});
  overlay.addEventListener('pointercancel', up, {capture: true});
  overlay.addEventListener('lostpointercapture', event => { if (gesture && event.pointerId === gesture.pointer) guard(() => finish(true))(); });
  // A click again on the selected part where others overlap it selects the one behind it; after the stage's own press and
  // release (which select the part the press keeps), and never for a press the base handle or the depth key took.
  overlay.addEventListener('pointerdown', guard(event => {
    press = event.button === 0 && event.isPrimary && !event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey && !app.depthHeld()
      && app.workspace() === 'animate' ? {x: event.clientX, y: event.clientY, uid: editor.selectedUid, joint: editor.selectedJoint, point: app.worldPoint(event)} : null;
  }), {capture: true});
  overlay.addEventListener('pointerup', guard(event => {
    const pressed = press;
    press = null;
    if (!pressed || gesture || Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) > CLICK_SLOP) return;
    app.posingHint?.();
    const hit = app.pick(pressed.point, {artwork: true}), parts = hit?.kind === 'segment-body' ? hit.parts ?? [] : [];
    if (parts.length < 2 || hit.uid !== editor.selectedUid) return;
    const at = pressed.uid === hit.uid ? parts.indexOf(pressed.joint) : -1;
    if (at >= 0) {
      editor.select(hit.uid, parts[(at + 1) % parts.length]);
      app.queueUI(); app.requestRender();
    }
    clearTimeout(behind?.timer);
    behind = {timer: setTimeout(() => { behind = null; say(); }, BEHIND_MESSAGE_MS)};
    say();
  }));
  // A double-click on the base puts the part back where it hangs.
  overlay.addEventListener('dblclick', guard(event => {
    const hit = !gesture && baseAt(event);
    if (!hit) return;
    event.preventDefault(); event.stopImmediatePropagation();
    const part = partOf(hit);
    app.pause(); app.finishEdit();
    partOffsets(editor)?.reset(part.uid, part.segment, 'offset');
    app.queueUI(); app.requestRender();
  }), {capture: true});
  // After the stage's own hover (which sets the cursor every move): over the base, the cursor and the message slot say what it does.
  overlay.addEventListener('pointermove', guard(event => {
    if (gesture || event.buttons) return;
    const hit = baseAt(event), next = hit ? partOf(hit) : null;
    if (next && !app.depthHeld()) overlay.style.cursor = 'move';
    if ((next?.segment ?? null) !== (hover?.segment ?? null) || next?.uid !== hover?.uid) { hover = next; say(); }
  }));
  overlay.addEventListener('pointerleave', () => { if (hover) { hover = null; say(); } });

  return {
    reset,
    /** The message slot's words while the base is dragged or the pointer rests on it: `stageHead.showMode`'s argument. */
    message() {
      const part = gesture ?? hover;
      if (!part && behind) {
        const name = editor.figure?.segments?.[editor.selectedJoint]?.name;
        return name ? {key: 'box-part-behind', icon: 'layers', title: name, message: `· ${interfaceText('blocksCharacters.part.clickBehind')}`} : null;
      }
      // With the depth key held a press turns what is under it, whatever handle is there: turning says what it does.
      if (!part || (!gesture && app.depthHeld())) return null;
      // The same words from the hover through the drag and after it: the slot does not change under a press or a release (a change of
      // its words lays the page out again, which cost a press and a release about 5 ms each), and Esc ends the drag as it ends any.
      return {key: 'box-part-move', icon: 'move', title: part.name, message: `· ${interfaceText('blocksCharacters.part.baseHint')}`};
    },
    /** The stage menu's rows for the selected part: put it back in place (a part that moves by its base), or reset all of its pose. */
    menuRows() {
      const part = partOffsets(editor) && selectedPart(editor);
      if (!part) return [];
      return [
        part.movable && {label: interfaceText('blocksCharacters.part.putBackInPlace'), labelKey: 'blocksCharacters.part.putBackInPlace', icon: 'reset', run: () => reset('offset')},
        {label: interfaceText('blocksCharacters.part.reset'), labelKey: 'blocksCharacters.part.reset', icon: 'reset', run: () => reset('all')},
      ].filter(Boolean);
    },
    cancel() { if (gesture) finish(false); },
  };
}
