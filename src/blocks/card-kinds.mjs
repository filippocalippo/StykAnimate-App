/**
 * What a card of the Library's Blocks source does, by the kind of thing it shows (docs/BLOCKS.md, "In the Library"):
 * `character`, `mob`, `item`, `block` or `ui`. The packages that make something of a card register its kind here:
 * the characters register `character` (the skin dialog, a player by name), the palette `block`, the items `item`.
 * The Library itself only lists, selects and asks this registry.
 *
 * A kind nobody registered is quiet: its cards can be selected and named, a double-click or Enter does nothing, it
 * cannot be dragged, and its ⋯ is not shown, so the Library never offers what does not work.
 *
 *   registerCardKind(kind, {
 *     activate(entry, context),          a double-click, Enter, or the empty state's Use your skin…
 *     drag(entry, context) → asset|null  what a drag to the stage carries: {name, insert(point)}; null: no drag
 *     menu(entry, context) → items       the card's ⋯ and right-click menu rows (src/ui/ui-menu.mjs items)
 *   }) → a function that removes the registration
 *
 * `context` is {service, library}: the game-art service (src/game-art/service.mjs) and the Library panel, whose
 * `say(message, error)` writes its status line.
 */

const kinds = new Map();
const listeners = new Set();
const QUIET = Object.freeze({registered: false, activate: null, drag: null, menu: () => []});

const notify = () => { for (const listener of listeners) { try { listener(); } catch (error) { queueMicrotask(() => { throw error; }); } } };

/** Registers what cards of `kind` do; a second registration of the same kind replaces the first. */
export function registerCardKind(kind, {activate = null, drag = null, menu = null} = {}) {
  if (typeof kind !== 'string' || !kind) throw new TypeError('A card kind is a name.');
  const handler = Object.freeze({registered: true, activate, drag, menu: menu ?? (() => [])});
  kinds.set(kind, handler);
  notify();
  return () => { if (kinds.get(kind) === handler) { kinds.delete(kind); notify(); } };
}

/** What cards of `kind` do: the registration, or the quiet default. */
export function cardKind(kind) { return kinds.get(kind) ?? QUIET; }

/** Whether a double-click or Enter on `entry` does something. */
export const canActivate = entry => typeof cardKind(entry?.kind).activate === 'function';

/** The menu rows of `entry`'s card: what its kind offers, never a row that does nothing. */
export function cardMenu(entry, context) {
  const items = cardKind(entry?.kind).menu(entry, context);
  return Array.isArray(items) ? items.filter(item => item === null || item && (typeof item.run === 'function' || item.command || item.submenu)) : [];
}

/** Runs `entry`'s activation; false when its kind has none. */
export async function activateCard(entry, context) {
  const activate = cardKind(entry?.kind).activate;
  if (typeof activate !== 'function') return false;
  await activate(entry, context);
  return true;
}

/** What a drag of `entry`'s card carries, or null: no drag. */
export function dragCard(entry, context) {
  const drag = cardKind(entry?.kind).drag;
  const asset = typeof drag === 'function' ? drag(entry, context) : null;
  return asset && typeof asset.insert === 'function' ? {...asset, source: 'blocks', name: asset.name ?? entry.name} : null;
}

/** Calls `listener` whenever a kind is registered or removed (the Library lists the character cards then). */
export function onCardKindsChanged(listener) { listeners.add(listener); return () => listeners.delete(listener); }
