/**
 * Pictures of box figures drawn by the engine's preview worker (src/engine/engine-pictures.mjs), for the turn dial, the skin
 * dialog and the Library's cards: a document of one figure in one pose, framed to fit, on transparency. A part is shown on its
 * own by hiding the figure's other segments, so the dial of a head shows the head in its view.
 *
 * A set of pictures (`boxPictures`) keeps the ones made last (at most `kept`, the least recently used released first) by a key
 * the caller computes from what the picture shows, so a dial repainted at the same view or a card scrolled back into sight draws
 * without asking again. It makes at most `lanes` at a time, the newest asked first, and drops an ask whose `wanted()` is false
 * by the time a lane is free (a card that scrolled away), so a fling through a long list asks only for what stays in sight.
 * `forget()` releases them all (a document closed, the game art changed). The dial and the skin dialog share one set of
 * bitmaps (`boxPicture`, `keptPicture`, `forgetPictures`); the Library keeps its own set of picture URLs.
 */
import {createFrame, createObject, emptyDocument} from '../demo.mjs';
import {bitmapURL, engineDocumentPicture, placement} from '../engine/engine-pictures.mjs';

/**
 * A set of pictures. `as` 'bitmap' keeps ImageBitmaps (closed when released), 'url' PNG blob URLs (revoked when released),
 * which an element can show as a background and a drag ghost can copy.
 */
export function boxPictures({kept: most = 32, lanes = Infinity, as = 'bitmap', draw = engineDocumentPicture} = {}) {
  const kept = new Map(); // key -> picture, least recently used first
  const asked = new Map(); // key -> {promise, resolve, document, size, margin, wanted}
  const waiting = []; // keys asked and not started, oldest first
  let running = 0;
  const release = picture => { if (as === 'url') URL.revokeObjectURL(picture); else picture?.close?.(); };
  function keep(key, picture) {
    if (kept.has(key)) release(kept.get(key));
    kept.delete(key);
    kept.set(key, picture);
    for (const [old, value] of kept) { if (kept.size <= most) break; kept.delete(old); release(value); }
  }
  function known(key) {
    const picture = kept.get(key);
    if (picture === undefined) return null;
    kept.delete(key); kept.set(key, picture);
    return picture;
  }
  /** Starts the newest asks while lanes are free; an ask nobody wants any more answers null without being drawn. */
  function pump() {
    while (running < lanes && waiting.length) {
      const key = waiting.pop(), ask = asked.get(key);
      if (!ask) continue;
      if (!ask.wanted()) { asked.delete(key); ask.resolve(null); continue; }
      running++;
      void make(key, ask).finally(() => { running--; pump(); });
    }
  }
  async function make(key, ask) {
    let result = null;
    try {
      const ratio = Math.min(3, globalThis.devicePixelRatio || 1), pixels = Math.max(8, Math.round(ask.size * ratio));
      const report = await ask.document();
      const picture = report && await draw(report, {width: pixels, height: pixels, placement: placement.fit(Math.round(ask.margin * ratio)), background: 0});
      if (picture?.artwork && asked.get(key) === ask) {
        result = as === 'url' ? await bitmapURL(picture.bitmap) : picture.bitmap;
        if (asked.get(key) === ask) keep(key, result); else { release(result); result = known(key); }
      } else picture?.bitmap.close?.();
    } catch { result = null; }
    if (asked.get(key) === ask) asked.delete(key);
    ask.resolve(result);
  }
  return {
    /** The picture kept for `key` (it counts as used), or null. */
    kept: known,
    /**
     * The picture `key` names, drawn from `document()` (a document, or a promise of one; called only when it is not kept) at
     * `size` CSS pixels square on this screen with `margin` CSS pixels around the artwork: a picture the set owns (never
     * close or revoke it), or null where the engine draws no preview or nobody `wanted()` it any more.
     */
    picture(key, document, {size, margin = 2, wanted = () => true}) {
      const picture = known(key);
      if (picture) return Promise.resolve(picture);
      const pending = asked.get(key);
      if (pending) { pending.wanted = wanted; return pending.promise; }
      let resolve;
      const promise = new Promise(done => { resolve = done; });
      asked.set(key, {promise, resolve, document, size, margin, wanted});
      waiting.push(key);
      pump();
      return promise;
    },
    /** Releases every picture kept and drops every ask (each answers null). */
    forget() {
      for (const picture of kept.values()) release(picture);
      kept.clear();
      for (const ask of asked.values()) ask.resolve(null);
      asked.clear(); waiting.length = 0;
    },
    get size() { return kept.size; },
    get pending() { return asked.size; },
  };
}

const dial = boxPictures({kept: 32});
/** The dial's and the skin dialog's picture kept for `key`, or null. */
export const keptPicture = key => dial.kept(key);
/** Closes every picture the dial and the skin dialog keep. */
export function forgetPictures() { dial.forget(); }

/**
 * A document of the figure `definition` in the pose of `object` (its angles, its box pose and its mirror), alone at the
 * origin; with `segment` (a segment id) every other segment hidden.
 */
export function poseDocument(definition, object, {segment = null} = {}) {
  const figure = segment == null ? definition : {...definition, segments: definition.segments.map(part => part.segment_id === segment ? part : {...part, visible: false})};
  const pose = createObject(figure, 1, 0, 0, {
    angles: [...(object.angles ?? figure.segments.map(part => part.angle_rad))],
    ...(object._stykBox ? {_stykBox: structuredClone(object._stykBox)} : {}),
    ...(object.image_text_flags ? {image_text_flags: object.image_text_flags} : {}),
  });
  const report = emptyDocument();
  report.figure_types = [figure];
  report.keyframes = [createFrame([pose])];
  return report;
}

/** A PNG's bytes as a data URL: a picture's document carries its picture as the file format does. */
export function pictureDataURL(bytes) {
  let text = '';
  for (let at = 0; at < bytes.length; at += 0x8000) text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  return `data:image/png;base64,${btoa(text)}`;
}

/**
 * The document of `made` (a character, a mob or an item from the game-art service: `{model, picture: {bytes}, name}`) as
 * `insertBoxFigure` would put it on the stage, seen at `facing` degrees, without touching the open document: what the skin
 * dialog's preview and the Library's cards draw. `editor` is the app's editor (its `boxFigureRecord` read).
 */
export function madeDocument(editor, made, {facing = 0, name = made.name} = {}) {
  const record = editor.boxFigureRecord({model: made.model, name: String(name || made.model.name || '').slice(0, 160), facing});
  const asset = record.figure.image_assets?.[0];
  if (asset) Object.assign(asset, {data_url: pictureDataURL(made.picture.bytes), mime_type: 'image/png'});
  return poseDocument(record.figure, record.object);
}

/**
 * The dial's and the skin dialog's picture `key` names, drawn from `document()` (called only when it is not kept) at `size`
 * CSS pixels square on this screen: an ImageBitmap the cache owns (never close it), or null where the engine draws no preview.
 */
export const boxPicture = (key, document, {size}) => dial.picture(key, document, {size});
