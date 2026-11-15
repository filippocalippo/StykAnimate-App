/**
 * Pictures of box figures drawn by the engine's preview worker (src/engine/engine-pictures.mjs), for the turn dial and the
 * skin dialog: a document of one figure in one pose, framed to fit, on transparency. A part is shown on its own by hiding
 * the figure's other segments, so the dial of a head shows the head in its view.
 *
 * The pictures made last are kept (at most `KEPT`, the least recently used closed first) by a key the caller computes from
 * what the picture shows, so a dial repainted at the same view draws without asking again; `forget()` closes them all (a
 * document closed, another opened).
 */
import {createFrame, createObject, emptyDocument} from '../demo.mjs';
import {engineDocumentPicture, placement} from '../engine/engine-pictures.mjs';

const KEPT = 32;
const kept = new Map(); // key -> ImageBitmap, least recently used first
const asked = new Map(); // key -> promise of a bitmap or null

/** The picture kept for `key`, or null. */
export function keptPicture(key) {
  const bitmap = kept.get(key);
  if (!bitmap) return null;
  kept.delete(key); kept.set(key, bitmap);
  return bitmap;
}

function keep(key, bitmap) {
  kept.get(key)?.close?.();
  kept.delete(key);
  kept.set(key, bitmap);
  for (const [old, picture] of kept) { if (kept.size <= KEPT) break; kept.delete(old); picture.close?.(); }
}

/** Closes every kept picture. */
export function forgetPictures() { for (const bitmap of kept.values()) bitmap.close?.(); kept.clear(); asked.clear(); }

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

/**
 * The picture `key` names, drawn from `document()` (called only when it is not kept) at `size` CSS pixels square on this
 * screen: an ImageBitmap the cache owns (never close it), or null where the engine draws no preview.
 */
export function boxPicture(key, document, {size}) {
  const known = keptPicture(key);
  if (known) return Promise.resolve(known);
  let asking = asked.get(key);
  if (asking) return asking;
  const ratio = Math.min(3, globalThis.devicePixelRatio || 1), pixels = Math.max(8, Math.round(size * ratio));
  asking = engineDocumentPicture(document(), {width: pixels, height: pixels, placement: placement.fit(Math.round(2 * ratio)), background: 0})
    .then(picture => {
      if (asked.get(key) !== asking) { picture?.bitmap.close?.(); return keptPicture(key); }
      asked.delete(key);
      if (!picture?.artwork) { picture?.bitmap.close?.(); return null; }
      keep(key, picture.bitmap);
      return picture.bitmap;
    }, () => { asked.delete(key); return null; });
  asked.set(key, asking);
  return asking;
}
