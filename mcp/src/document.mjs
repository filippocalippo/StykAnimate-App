/**
 * Drives StykAnimate's document model headlessly for the MCP server.
 *
 * The engine owns the document and every edit (D19): this module loads the engine
 * in-process (no worker threads, exactly as the unit tests do), installs an engine
 * owner on an Editor, and runs every edit as a session call. It reuses the app's own
 * factories (`startup-document.mjs`) and export path (`makeProjectFile`), so the result
 * is the data the app creates and opens, and a project saved here opens in the app.
 * Nothing here touches the network or writes outside the paths a caller gives it.
 */
import {loadEngine} from '../../src/engine/engine.mjs';
import {useEngine} from '../../src/engine/engine-open.mjs';
import {Editor} from '../../src/editor.mjs';
import {installEngineOwner, snapshotDocument} from '../../src/engine/engine-owner.mjs';
import {makeProjectFile} from '../../src/engine/engine-document-export.mjs';
import {createStartupDocument} from '../../src/startup-document.mjs';

let loaded = null;

/** Loads the engine once per process. */
export function ensureEngine() {
  if (loaded) return loaded;
  return loaded = (async () => {
    const engine = await loadEngine({workers: 0});
    useEngine(engine);
    return engine;
  })();
}

/**
 * A document in the engine, with the editor that edits it. Every method below runs
 * one session call; the editor's read view keeps the state the engine holds.
 */
export class AnimationDocument {
  /**
   * @param {{width?: number, height?: number}} [canvas] the scene size in pixels
   *   (the app's startup landscape, 960×540, when none is given).
   */
  constructor({width, height} = {}) {
    const canvas = Number.isFinite(width) && Number.isFinite(height)
      ? {width: Math.round(width), height: Math.round(height)} : undefined;
    this.editor = new Editor({demo: false, layerTimeline: true, propertyChannels: true});
    this.editor.load(structuredClone(createStartupDocument({canvas})));
    this.owner = installEngineOwner(this.editor, {verify: false});
    if (!this.owner.ready()) throw new Error('The document has no engine session.');
  }

  /** The figure type id of a named figure in the document, or null. */
  _typeId(name) {
    return this.editor.report.figure_types.find(figure => figure.name === name)?.figure_type_id ?? null;
  }

  /** The figure's definition by object uid, or null. */
  _definition(object) {
    return this.editor.report.figure_types.find(figure => figure.figure_type_id === object.figure_type_id) ?? null;
  }

  /** The object record of figure `uid` at the playhead, or null. */
  _object(uid) {
    return this.editor.evaluatedFrame.objects.find(object => object.unique_id === uid) ?? null;
  }

  /**
   * Adds a figure of a figure type (a figure's name, or its id) and returns its
   * unique id — an integer the other tools name the figure with.
   */
  createFigure({name, x, y} = {}) {
    let typeId;
    if (Number.isInteger(name)) typeId = name;
    else if (typeof name === 'string') typeId = this._typeId(name);
    else typeId = this._typeId('Blue');
    if (typeId == null) throw new Error(`No figure named "${name}" in the document.`);
    this.editor.addFigure(typeId);
    const uid = this.editor.selectedUid;
    if (uid == null) throw new Error('The figure was not added.');
    if (Number.isFinite(x) || Number.isFinite(y)) {
      this.editor.select(uid);
      const object = this.editor.object;
      this.editor.updateObject({
        root_x: Number.isFinite(x) ? x : object.root_x,
        root_y: Number.isFinite(y) ? y : object.root_y,
      });
    }
    return uid;
  }

  /**
   * The bone index and name of a segment of figure `uid`, by name or by index.
   * Returns null when the figure or bone is unknown.
   */
  _bone(uid, bone) {
    const object = this._object(uid);
    if (!object) return null;
    const definition = this._definition(object);
    if (!definition) return null;
    let index;
    if (Number.isInteger(bone)) index = bone;
    else {
      index = definition.segments.findIndex(segment => segment.name === bone);
      if (index < 0) return null;
    }
    if (index < 0 || index >= definition.segments.length) return null;
    return {index, segment: definition.segments[index], object};
  }

  /**
   * Sets the angle of one bone of a figure, at the playhead, in degrees. Poses apply
   * to the frame the playhead is on; call `addKeyframe` to capture them on the timeline.
   */
  setBonePose(uid, bone, angleDeg) {
    const found = this._bone(uid, bone);
    if (!found) throw new Error(`No figure ${uid} with bone "${bone}".`);
    this.editor.select(uid, found.index);
    const made = this.editor.setSegmentValues({angle: angleDeg});
    if (!made) throw new Error('The bone pose was not applied.');
    const evaluated = this.editor.evaluatedFrame.objects.find(object => object.unique_id === uid);
    return {uid, bone: found.segment.name ?? found.segment.segment_id,
      angleDeg: evaluated ? evaluated.angles[found.index] * 180 / Math.PI : angleDeg};
  }

  /** Moves a figure's origin (its root) on the frame the playhead is on. */
  moveFigure(uid, {x, y}) {
    const object = this._object(uid);
    if (!object) throw new Error(`No figure ${uid}.`);
    this.editor.select(uid);
    this.editor.updateObject({
      root_x: Number.isFinite(x) ? x : object.root_x,
      root_y: Number.isFinite(y) ? y : object.root_y,
    });
    const moved = this.editor.object;
    return {uid, x: moved.root_x, y: moved.root_y};
  }

  /** Moves the playhead to a tick (frame). */
  seek(tick) {
    this.editor.seek(Math.max(0, Math.round(tick)));
    return tick;
  }

  /** The figure types in the document, as a plain list. */
  figureTypes() {
    return this.editor.report.figure_types.map(figure => ({
      id: figure.figure_type_id,
      name: figure.name,
      bones: figure.segments.map((segment, index) => ({
        index, id: segment.segment_id,
        name: segment.name ?? `Segment ${segment.segment_id}`,
        parent: segment.parent_id,
      })),
    }));
  }

  /**
   * Inserts a keyframe on the active layer at `tick`, capturing the pose the playhead
   * shows there. Returns the tick at which the pose was captured.
   */
  addKeyframe(tick = this.editor.tick) {
    const at = Number.isFinite(tick) ? Math.max(0, Math.round(tick)) : this.editor.tick;
    this.editor.seek(at);
    const layer = this.editor.activeLayerId;
    this.editor.sheetInsertKey([layer], at);
    return {tick: at, layer};
  }

  /** The timeline: the frame rate, how many ticks the scene holds, and the layer keys. */
  timeline() {
    return {fps: this.editor.report.fps, ticks: this.editor.totalTicks,
      keys: this.editor.layerFrameKeys(this.editor.activeLayerId).map(key => key.tick)};
  }

  /**
   * Exports the document as a `.styk` project (the app's native project format),
   * through the engine's own save path. Returns the file's bytes.
   */
  saveProject(name = 'Animation') {
    const made = makeProjectFile({join: null, cancelled: () => false,
      request: {snapshots: [snapshotDocument(this.editor.report)], scopes: [], name}});
    return Buffer.from(made.bytes);
  }

  /** Releases the engine session; call when the document is done. */
  dispose() {
    this.owner?.release();
    this.owner = null;
  }
}
