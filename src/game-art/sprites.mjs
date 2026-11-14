import {crop} from './pictures.mjs';

/** The interface sprites a film needs (hearts, hunger, armour, air, the hotbar and its selection, the experience
 * bar), keyed `ui/<name>`. Each edition keeps them as separate pictures in current versions; older ones (and
 * Bedrock's legacy sheets) keep them on two shared sheets, here as rectangles in pixels of a 256-wide sheet, scaled
 * for a pack drawn at a higher resolution. */
export const UI_SPRITES = Object.freeze([
  ['heart_full', 'icons', 52, 0, 9, 9], ['heart_half', 'icons', 61, 0, 9, 9], ['heart_empty', 'icons', 16, 0, 9, 9],
  ['heart_hardcore_full', 'icons', 52, 45, 9, 9], ['heart_hardcore_half', 'icons', 61, 45, 9, 9],
  ['food_full', 'icons', 52, 27, 9, 9], ['food_half', 'icons', 61, 27, 9, 9], ['food_empty', 'icons', 16, 27, 9, 9],
  ['armor_full', 'icons', 34, 9, 9, 9], ['armor_half', 'icons', 25, 9, 9, 9], ['armor_empty', 'icons', 16, 9, 9, 9],
  ['air', 'icons', 16, 18, 9, 9],
  ['experience_bar_background', 'icons', 0, 64, 182, 5], ['experience_bar_progress', 'icons', 0, 69, 182, 5],
  ['hotbar', 'widgets', 0, 0, 182, 22], ['hotbar_selection', 'widgets', 0, 22, 24, 23],
  ['hotbar_offhand_left', 'widgets', 24, 22, 29, 24],
]);

/**
 * Adds every interface sprite the archive has.
 * @param {{layers, builder, add, decode, sprite: (name: string) => string[], sheet: (sheet: string) => string|null}} options
 *   `sprite` lists where a separate picture of the sprite may be (first found wins), `sheet` where a shared sheet is.
 */
export async function readSprites({layers, builder, add, decode, sprite, sheet}) {
  const sheets = new Map();
  const loadSheet = async name => {
    if (sheets.has(name)) return sheets.get(name);
    const path = sheet(name), bytes = path ? await layers.read(path) : null;
    let picture = null;
    try { picture = bytes ? {path, picture: await decode(bytes, path)} : null; } catch { picture = null; }
    sheets.set(name, picture);
    return picture;
  };
  for (const [key, sheetName, x, y, w, h] of UI_SPRITES) {
    const spec = {key: `ui/${key}`, kind: 'ui', id: key, category: 'Interface'};
    const own = sprite(key).find(path => layers.has(path));
    if (own) { await add({...spec, side: [{path: own, tint: null}]}); continue; }
    const whole = await loadSheet(sheetName);
    if (!whole) continue;
    const scale = whole.picture.width / 256, cutPath = `${whole.path}#${key}`;
    // The cut is handed to the builder as if it were a file of its own, so it is encoded and named like any other.
    builder.decoded.set(cutPath, {picture: crop(whole.picture, Math.round(x * scale), Math.round(y * scale), Math.round(w * scale), Math.round(h * scale)), animation: null});
    await add({...spec, side: [{path: cutPath, tint: null}]});
  }
}
