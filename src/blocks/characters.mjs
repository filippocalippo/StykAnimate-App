/**
 * Block characters in the app (docs/BLOCKS.md, "Box figures", "Items"): adding one, turning it and its parts, its looks,
 * and items in its hands. The one module the app calls (`installBlocksCharacters`, from src/app.mjs); the parts are
 *
 *   - the Library's cards (card-kinds.mjs): Characters (Your skin…, Player name…), Mobs, Items and Interface pictures.
 *     A double-click or Enter puts one at the stage's centre, a drag at the pointer; an item dragged over a joint of any
 *     figure says where it will be held and, dropped there, is inserted and joined in one history step;
 *   - the skin dialog (skin-dialog.mjs), also offered for a skin dropped on the stage and from the Add menu;
 *   - turning on the stage and by keys (box-turn.mjs), and the sections of Properties (box-sections.mjs).
 *
 * Every figure is made by the game art service (`character`, `playerCharacter`, `item`, `sprite`) and inserted by the
 * engine (`insertBoxFigure`), one history step.
 */
import {t as interfaceText} from '../localization.mjs';
import {messageError} from '../localized-error.mjs';
import {figureRows, findFigureType} from '../figure-types.mjs';
import {appUI, blockEditGuard, commitSettings, gameArt} from './app-context.mjs';
import {POSING_HINTS} from './blocks-settings.mjs';
import {registerCardKind} from './card-kinds.mjs';
import {installBlockEntities} from './block-entity.mjs';
import {installBoxSections} from './box-sections.mjs';
import {boxPose, installBoxTurning} from './box-turn.mjs';
import {installPartHandles} from './part-handles.mjs';
import {chooseSkinFile, looksLikeSkin, openSkinDialog} from './skin-dialog.mjs';

/** The name of joint `id` of figure `uid` as a person reads it: the part's name, else "Joint 4"; the origin is "origin". */
function jointName(editor, uid, id) {
  if (id === 0) return interfaceText('blocksCharacters.origin');
  const object = editor.selectionFrame.objects.find(entry => entry.unique_id === uid);
  const figure = object && findFigureType(editor.report.figure_types, object.figure_type_id);
  const segment = figure?.segments?.find(entry => entry.segment_id === id);
  return segment?.name || interfaceText('builderSurfaceUi.jointNumber', {id});
}
const figureName = (editor, uid) => {
  const object = editor.selectionFrame.objects.find(entry => entry.unique_id === uid);
  return (object && findFigureType(editor.report.figure_types, object.figure_type_id)?.name) || interfaceText('inspectorView.figure');
};

/**
 * Inserts `made` (a character, an item or an interface picture from the game art service: `{model, picture: {bytes},
 * name, source}`) into `editor`'s document, standing at `at` (the canvas's centre when absent) with `steps` views a turn
 * (16, or the figure's own); with `hold` (`{uid, id}`: a figure and one of its joints) it is joined there in the same
 * history step, at the playhead or across `frames` (a range of the timeline), and laid at rest in the hand: a join keeps a
 * figure where it was on the stage, and an item dropped on a hand is held the way the hand holds it, whatever the holder's
 * view or roll. Answers the new figure's pose, selected.
 */
export function placeFigure(editor, made, {at = null, name = made.name, hold = null, steps = null, frames = null, label = 'Hold item'} = {}) {
  // A long animal's model says it is first seen from its side (`facing`, docs/BLOCKS.md, "A model made for posing").
  const options = {model: made.model, picture: made.picture.bytes, name: String(name || made.model.name).slice(0, 160), source: made.source,
    ...(at ? {at: {x: at.x, y: at.y}} : {}), ...(steps === 16 ? {steps: 16} : {}), ...(made.model.facing ? {facing: made.model.facing} : {})};
  if (!hold) return editor.insertBoxFigure(options);
  let object;
  editor.movieclipBatch(label, () => {
    object = editor.insertBoxFigure(options);
    const range = {uids: [object.unique_id], atPlayhead: !frames};
    editor.joinFiguresInFrames(hold.uid, hold.id, frames, range);
    editor.resetPoseInFrames(frames, range);
  });
  return object;
}

/**
 * Installs the Blocks characters. `app` is what they reach of the app: `{editor, state, viewport, overlay, inspector,
 * actions, worldPoint, pick, jointAt, pause, finishEdit, setTool, queueUI, requestRender, syncModeMessage, fail, guarded,
 * rangeFrames, builderActive, workspace, settings, library, depthHeld, pickArtwork}`. Answers what the app's keys, messages and
 * drops call: `{run, release, held, message, addMenuRows, offerSkin, cancel}`.
 */
export function installBlocksCharacters(app) {
  const {editor} = app;
  let drop = null; // what an item dragged over the stage would be held by, for the message slot
  const hasBoxFigures = () => figureRows(editor.report.figure_types ?? []).some(row => row.kind === 'Box' || row.kind === 'Item');
  const context = {...app, hasBoxFigures, chooseSkinFile: () => chooseSkinFile(),
    say: message => appUI()?.toasts?.show({message: interfaceText(message.messageKey, message.messageParams), messageKey: message.messageKey, messageParams: message.messageParams})};
  /**
   * The first few times a person clicks or adds a block character (once a session, three times in all), the message slot says how
   * it turns: Q and E, Shift to tilt, D and a drag. Quiet (the slot's hint, below every other message) and gone in a few seconds.
   */
  let hinted = false;
  context.posingHint = () => {
    const shown = Number(app.settings()?.blocksPosingHints) || 0;
    if (hinted || shown >= POSING_HINTS || app.workspace() !== 'animate' || !editor.figure?._styk?.box || editor.figure._styk.box.item) return;
    hinted = true;
    appUI()?.toasts?.show({message: interfaceText('blocksCharacters.posingHint'), messageKey: 'blocksCharacters.posingHint', slot: 'hint', timeout: 7000});
    commitSettings({blocksPosingHints: shown + 1});
  };
  const turning = installBoxTurning(context);
  const parts = installPartHandles(context);

  // Flip (Shift+H, Shift+V, the quick button, the menu) with a part of a box figure selected turns the whole character the other
  // way, the part staying selected: a part's angle flipped alone is not what a person flipping a character means.
  for (const [id, axis] of [['mirror', 'horizontal'], ['mirror-vertical', 'vertical']]) {
    const flip = app.actions?.[id];
    if (typeof flip !== 'function') continue;
    app.actions[id] = (...args) => {
      const uid = editor.selectedUid, joint = editor.selectedJoint;
      if (editor.selectedUids?.size !== 1 || !(joint >= 0) || !editor.figure?._styk?.box) return flip(...args);
      editor.select(uid, -1);
      try { return app.rangeFrames() ? editor.mirrorFiguresInFrames(axis, app.rangeFrames()) : editor.mirrorFigure(axis); }
      finally { editor.select(uid, joint); }
    };
  }
  const sections = installBoxSections(context);
  installBlockEntities(context);

  /** Says `key` in the message slot with Undo, as a wide edit does ("Diamond Sword held in Steve · Right hand · Undo"). */
  const done = (key, params) => {
    const current = blockEditGuard(editor, {unchanged: true});
    appUI()?.toasts?.show({message: interfaceText(key, params), messageKey: key, messageParams: params,
      actions: [{label: interfaceText('common.undo'), run: () => { if (current()) { editor.undo(); app.queueUI(); app.requestRender(); } }}]});
  };

  /**
   * Inserts `made` (a character or an item from the service, or a player) at `at` (the stage's centre when absent), and with
   * `hold` joins it to that joint of another figure in the same history step. Answers the new figure's pose.
   */
  function place(made, {at = null, name = made.name, hold = null} = {}) {
    if (app.builderActive()) throw messageError(new Error(''), 'app.finishTheFigureOrReturnToAnimateTo2', {});
    app.pause(); app.finishEdit();
    const object = placeFigure(editor, made, {at, name, hold, steps: Number(app.settings()?.blocksTurnSteps), frames: hold ? app.rangeFrames() || null : null,
      label: interfaceText('blocksCharacters.holdItem')});
    app.setTool('select'); app.queueUI(); app.requestRender();
    if (!hold) context.posingHint();
    return object;
  }
  const guardedAsync = run => async (...args) => { try { return await run(...args); } catch (error) { app.fail(error); return null; } };

  // ---- the Library's cards

  /** A card's merged catalogue entry: the Library lists mobs from the shapes, which the catalogue knows in full. */
  async function full(entry, service) {
    return (await service.catalogue()).get(entry.key) ?? entry;
  }
  const insertMob = guardedAsync(async (entry, at) => {
    const current = blockEditGuard(editor);
    const service = await gameArt(), mob = await full(entry, service);
    const made = await service.character(mob);
    if (current()) place(made, {at, name: mob.name ?? made.name});
  });
  /** Where an item dropped at `point` is held: the joint under it, or the hand of the box part under it. Null: nowhere. */
  function holderAt(point) {
    if (!point || app.workspace() !== 'animate') return null;
    const joint = app.jointAt(point);
    if (joint && joint.uid != null && !app.isLocked?.(joint.uid)) {
      // A hand shows no handle (a place to hold, not posed): the end of the part it hangs from holds in the hand.
      const hand = boxPose(editor, joint.uid)?.parts.find(part => part.node && part.parent === joint.id);
      return {uid: joint.uid, id: hand?.segment ?? joint.id ?? 0};
    }
    const hit = app.pick(point, {artwork: true});
    if (!hit || hit.uid == null || !(hit.joint >= 0)) return null;
    const pose = boxPose(editor, hit.uid), segment = hit.id;
    const hand = pose?.parts.find(part => part.node && part.parent === segment);
    return hand ? {uid: hit.uid, id: hand.segment} : null;
  }
  function itemAsset(entry, make) {
    return {
      name: entry.name,
      kind: 'figure',
      /** Over the stage: what the drop would hold it in, said in the message slot and on the cursor. */
      over(point) {
        const holder = point ? holderAt(point) : null;
        const next = holder ? {...holder, figure: figureName(editor, holder.uid), part: jointName(editor, holder.uid, holder.id)} : null;
        if (next?.uid !== drop?.uid || next?.id !== drop?.id) { drop = next; app.syncModeMessage(); }
        return next ? interfaceText('blocksCharacters.dropToHold', {figure: next.figure, part: next.part}) : null;
      },
      insert: guardedAsync(async point => {
        const hold = holderAt(point), current = blockEditGuard(editor, {unchanged: Boolean(hold)});
        drop = null; app.syncModeMessage();
        const service = await gameArt(), item = await full(entry, service), made = await make(service, item);
        if (!current()) return;
        place(made, {at: point, name: item.name ?? made.name, hold});
        // Held, the item is said with Undo: one step did two things. Placed alone, it is simply there.
        if (hold) done('blocksCharacters.heldIn', {name: item.name ?? made.name, figure: figureName(editor, hold.uid), part: jointName(editor, hold.uid, hold.id)});
      }),
      leave() { if (drop) { drop = null; app.syncModeMessage(); } },
    };
  }
  const makeItem = (service, entry) => service.item(entry);
  const makeSprite = (service, entry) => service.sprite(entry);
  const addRow = run => ({label: interfaceText('blocksCharacters.addToStage'), labelKey: 'blocksCharacters.addToStage', icon: 'plus', run});

  const removals = [
    registerCardKind('character', {
      activate: entry => openSkinDialog({app: context, place, mode: entry.id === 'player-name' ? 'name' : 'file'}),
      menu: entry => [{label: interfaceText(entry.id === 'player-name' ? 'blocksCharacters.lookUpPlayer' : 'blocksCharacters.chooseSkin'), icon: 'person',
        run: () => openSkinDialog({app: context, place, mode: entry.id === 'player-name' ? 'name' : 'file'})}],
    }),
    registerCardKind('mob', {
      activate: entry => insertMob(entry, null),
      drag: entry => ({name: entry.name, kind: 'figure', insert: point => insertMob(entry, point)}),
      menu: entry => [addRow(() => insertMob(entry, null))],
    }),
    registerCardKind('item', {
      activate: entry => itemAsset(entry, makeItem).insert(null),
      drag: entry => itemAsset(entry, makeItem),
      menu: entry => [addRow(() => itemAsset(entry, makeItem).insert(null))],
    }),
    registerCardKind('ui', {
      activate: entry => itemAsset(entry, makeSprite).insert(null),
      drag: entry => ({...itemAsset(entry, makeSprite), over: () => null}),
      menu: entry => [addRow(() => itemAsset(entry, makeSprite).insert(null))],
    }),
  ];

  // What was read of a figure's source goes when the game art changes.
  void gameArt().then(service => service.on?.('changed', () => sections.forget())).catch(() => {});

  /** Library › Blocks with its search focused (the Add menu's Blocks…). */
  async function openBlocks() {
    const library = app.library();
    if (!library) return;
    library.activate?.('library');
    await library.setSource('blocks');
    const search = library.container?.querySelector('.library-search input');
    search?.focus(); search?.select?.();
  }

  return {
    /** The Add menu's rows, after Image…: Character from skin… and Blocks…. */
    addMenuRows: () => app.workspace() === 'rig' ? [] : [
      {label: interfaceText('blocksCharacters.characterFromSkin'), labelKey: 'blocksCharacters.characterFromSkin', icon: 'person', run: () => openSkinDialog({app: context, place, mode: 'file'}).catch(app.fail)},
      {label: interfaceText('blocksCharacters.blocks'), labelKey: 'blocksCharacters.blocks', icon: 'tiles', run: () => openBlocks().catch(app.fail)},
    ],
    /**
     * A PNG dropped on the stage: when it has a skin's size, the skin dialog offers the character, with Add as picture for an
     * ordinary image. Resolves 'picture' when the app should import it as a picture, else what the dialog did.
     */
    async offerSkin(file) {
      const current = blockEditGuard(editor);
      if (app.workspace() !== 'animate' || !(await looksLikeSkin(file))) return 'picture';
      return current() ? openSkinDialog({app: context, place, mode: 'file', file, offerPicture: true}) : 'cancel';
    },
    run: (id, event, modifiers) => turning.run(id, event, modifiers),
    release: id => turning.release(id),
    held: down => turning.held(down),
    /** The stage header's mode message: a turn under way or the depth key held, or where a dragged item would be held. */
    message() {
      if (drop) return {key: 'box-drop', icon: 'join-figure', title: interfaceText('blocksCharacters.dropToHold', {figure: drop.figure, part: drop.part}), message: ''};
      // Build opens a box figure unchanged; what it cannot change there it says while it is open (its joints are its shape's).
      if (app.workspace() === 'rig' && editor.figure?._styk?.box) return {key: 'box-build', icon: 'lock', title: interfaceText('blocksCharacters.build.title'),
        titleKey: 'blocksCharacters.build.title', message: interfaceText('blocksCharacters.build.message'), messageKey: 'blocksCharacters.build.message'};
      return parts.message() ?? turning.message();
    },
    /** The stage menu's rows for a selected part of a box figure (put it back in place, reset it). */
    menuRows: () => parts.menuRows(),
    cancel: () => { parts.cancel(); turning.cancel(); },
    dispose() { for (const remove of removals) remove(); },
  };
}
